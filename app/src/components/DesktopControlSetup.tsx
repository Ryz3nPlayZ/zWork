import { useCallback, useEffect, useRef, useState } from "react";
import { Check } from "lucide-react";
import { api, type DesktopStatus } from "../lib/api";
import { IS_TAURI } from "../lib/platform";
import { cn } from "../lib/cn";
import { Badge, Button } from "./page/Page";

/** The name macOS shows in Privacy & Security for zWork's helper. */
export const HELPER_NAME = "zWork Desktop Control";

type Step = "accessibility" | "screen_recording";

const STEPS: { id: Step; label: string; hint: string }[] = [
  { id: "accessibility", label: "Control your apps", hint: "Lets zWork click, type and read what's in a window." },
  { id: "screen_recording", label: "See your screen", hint: "Lets zWork look at a window when it can't read it." },
];

async function openPrivacyPane(step: Step) {
  if (!IS_TAURI) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("open_macos_privacy_pane", { pane: step }).catch(() => {});
}

/**
 * Desktop-control permission state, read from the backend every 2 s while
 * mounted and again when the window gets focus (the user coming back from
 * System Settings). Reading never shows anything to the user, so the poll
 * can't cause a prompt loop.
 */
export function useDesktopControl() {
  const [status, setStatus] = useState<DesktopStatus | null>(null);
  const alive = useRef(true);

  const refresh = useCallback(async () => {
    try {
      const st = await api.desktopStatus();
      if (alive.current) setStatus(st);
      return st;
    } catch {
      return null;
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void refresh();
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, 2000);
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => {
      alive.current = false;
      window.clearInterval(id);
      window.removeEventListener("focus", onFocus);
    };
  }, [refresh]);

  const ready = !!status?.driver_ok && status.accessibility && status.screen_recording;
  return { status, ready, refresh, setStatus };
}

/**
 * The two steps that turn on desktop control on a Mac, in order. The first
 * click on a step asks macOS (one system prompt); if the permission is still
 * off after that, the button opens the right System Settings page instead,
 * since macOS doesn't ask twice.
 */
export function DesktopControlSteps({
  status,
  onStatus,
}: {
  status: DesktopStatus | null;
  onStatus: (st: DesktopStatus) => void;
}) {
  const [asked, setAsked] = useState<Partial<Record<Step, boolean>>>({});
  const [busy, setBusy] = useState<Step | null>(null);

  if (status && !status.driver_ok) {
    return (
      <p className="py-3.5 text-[12px] leading-relaxed text-ink-muted">
        Desktop control isn't included in this copy of zWork. Everything else works without it; reinstalling zWork
        adds it back.
      </p>
    );
  }

  const on = (step: Step) => !!status && !!status[step];
  const next = STEPS.find((s) => !on(s.id))?.id ?? null;

  const turnOn = async (step: Step) => {
    if (asked[step]) {
      await openPrivacyPane(step);
      return;
    }
    setBusy(step);
    try {
      onStatus(await api.desktopGrant());
    } catch {
      // The poll picks up whatever happened.
    } finally {
      setAsked((a) => ({ ...a, [step]: true }));
      setBusy(null);
    }
  };

  return (
    <ol className="divide-y divide-line-soft">
      {STEPS.map((s, i) => {
        const done = on(s.id);
        const current = next === s.id;
        return (
          <li key={s.id} className="flex items-center gap-3 py-3.5" data-step={s.id}>
            <span
              aria-hidden
              className={cn(
                "flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[11px] font-semibold tabular-nums",
                done ? "bg-success/15 text-ink" : current ? "bg-ink text-paper" : "bg-paper-sunken text-ink-muted",
              )}
            >
              {done ? <Check className="h-3.5 w-3.5" /> : i + 1}
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 text-[13px] font-medium text-ink">
                <span>{s.label}</span>
                {status && done && <Badge tone="success">On</Badge>}
              </div>
              <div className="mt-0.5 text-[11.5px] leading-relaxed text-ink-muted">
                {current && asked[s.id]
                  ? `In System Settings, switch on ${HELPER_NAME}. zWork notices by itself.`
                  : s.hint}
              </div>
            </div>
            {status && !done && (
              <Button
                variant={current ? "primary" : "secondary"}
                disabled={!current || busy !== null}
                onClick={() => void turnOn(s.id)}
                aria-label={asked[s.id] ? `Open System Settings for ${s.label.toLowerCase()}` : `Turn on: ${s.label}`}
              >
                {busy === s.id ? "Asking…" : asked[s.id] ? "Open System Settings" : "Turn on"}
              </Button>
            )}
          </li>
        );
      })}
    </ol>
  );
}
