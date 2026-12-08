import { useEffect, useState } from "react";
import { IS_TAURI, isMacOS } from "../lib/platform";
import { DesktopControlSteps, HELPER_NAME, useDesktopControl } from "./DesktopControlSetup";

const DISMISS_KEY = "zwork:permission-prompt-dismissed";

/**
 * First-run card on a Mac: turns on desktop control in two steps. Shown once
 * after onboarding while a permission is missing; "Not now" or finishing both
 * steps puts it away for good (Settings → Desktop control has the same steps).
 */
export function PermissionPrompt() {
  const [dismissed, setDismissed] = useState(
    () => !IS_TAURI || !isMacOS() || localStorage.getItem(DISMISS_KEY) === "true",
  );
  if (dismissed) return null;
  return (
    <PermissionCard
      onClose={() => {
        localStorage.setItem(DISMISS_KEY, "true");
        setDismissed(true);
      }}
    />
  );
}

function PermissionCard({ onClose }: { onClose: () => void }) {
  const { status, ready, setStatus } = useDesktopControl();

  // Both steps done: say so briefly, then put the card away for good.
  useEffect(() => {
    if (!ready) return;
    const id = window.setTimeout(onClose, 1200);
    return () => window.clearTimeout(id);
  }, [ready, onClose]);

  // Nothing to set up (no helper in this copy), or still reading.
  if (!status || !status.driver_ok) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-scrim/40 p-4 backdrop-blur-sm animate-fade-in"
      role="dialog"
      aria-modal="true"
      aria-labelledby="desktop-control-title"
    >
      <div className="max-h-[calc(100vh-32px)] w-full max-w-[400px] overflow-y-auto rounded-2xl border border-line bg-paper-raised px-5 pt-5 shadow-pop">
        <h2 id="desktop-control-title" className="text-[16px] font-semibold leading-tight text-ink">
          {ready ? "Desktop control is on" : "Let zWork use your other apps"}
        </h2>
        <p className="mt-1 text-[12px] leading-relaxed text-ink-muted">
          macOS asks you to allow this once. It's listed as {HELPER_NAME} in System Settings.
        </p>
        <div className="mt-2">
          <DesktopControlSteps status={status} onStatus={setStatus} />
        </div>
        <div className="flex justify-end py-4">
          <button
            onClick={onClose}
            className="ring-focus press rounded-lg px-3 py-1.5 text-[12px] font-medium text-ink-muted transition-colors duration-150 ease-smooth hover:bg-state-hover hover:text-ink"
          >
            {ready ? "Done" : "Not now"}
          </button>
        </div>
      </div>
    </div>
  );
}
