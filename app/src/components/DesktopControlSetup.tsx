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

// macOS asks only once per permission, so remember that we asked: from then on
// the button goes straight to the right System Settings pane.
const ASKED_KEY = "zwork:desktop-control-asked";
function readAsked(): Partial<Record<Step, boolean>> {
  try {
    return JSON.parse(localStorage.getItem(ASKED_KEY) || "{}");
  } catch {
    return {};
  }
}

/**
 * The two permissions that turn on desktop control on a Mac, in order, each
 * with one state: On, Off, or Waiting (asked, not switched on yet). The first
 * click on a step asks macOS (one system prompt); after that the button opens
 * the right System Settings pane, since macOS doesn't ask twice. A step that
 * needs the one before it says so instead of showing a faded button.
 */
export function DesktopControlSteps({
  status,
  onStatus,
}: {
  status: DesktopStatus | null;
  onStatus: (st: DesktopStatus) => void;
}) {
  const [asked, setAsked] = useState(readAsked);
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
  // The read can fail (helper slow to answer): say so rather than show "Off".
  const unknown = !!status?.error;
  const next = STEPS.find((s) => !on(s.id))?.id ?? null;
  // Grants made for an old standalone CuaDriver.app don't carry over to the
  // bundled helper, so say why macOS asks again before anyone wonders.
  const oldDriver = !!status?.old_driver && next !== null;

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
      const all = { ...readAsked(), ...asked, [step]: true };
      try {
        localStorage.setItem(ASKED_KEY, JSON.stringify(all));
      } catch {
        /* private mode: it just asks again next time */
      }
      setAsked(all);
      setBusy(null);
    }
  };

  return (
    <>
      {oldDriver && (
        <p className="pt-3.5 text-[12px] leading-relaxed text-ink-muted" data-testid="old-driver-reask">
          zWork now has its own helper, {HELPER_NAME}, so macOS asks one more time, even if you allowed CuaDriver
          before.
        </p>
      )}
      <ol className="divide-y divide-line-soft">
        {STEPS.map((s, i) => {
          const done = on(s.id);
          const current = next === s.id;
          const waiting = !done && current && !!asked[s.id];
          return (
            <li key={s.id} className="flex items-center gap-3 py-3.5" data-step={s.id}>
              <span
                aria-hidden
                className={cn(
                  "flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[11px] font-semibold tabular-nums",
                  done ? "bg-success/15 text-ink" : "bg-paper-sunken text-ink-muted",
                )}
              >
                {done ? <Check className="h-3.5 w-3.5" /> : i + 1}
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2 text-[13px] font-medium text-ink">
                  <span>{s.label}</span>
                  {status && (
                    <Badge tone={done ? "success" : "neutral"}>
                      {done ? "On" : unknown ? "Couldn't check" : waiting ? "Waiting for you" : "Off"}
                    </Badge>
                  )}
                </div>
                <div className="mt-0.5 text-[11.5px] leading-relaxed text-ink-muted">
                  {waiting
                    ? `In System Settings, switch on ${HELPER_NAME}, not an older "CuaDriver" entry. zWork notices by itself.`
                    : s.hint}
                </div>
              </div>
              {status && !done && !current && (
                <span className="shrink-0 text-[12px] text-ink-muted">After step {i}</span>
              )}
              {status && !done && current && (
                <Button
                  variant="primary"
                  disabled={busy !== null}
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
    </>
  );
}
