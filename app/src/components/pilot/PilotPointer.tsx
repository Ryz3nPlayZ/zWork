/**
 * The quick-control pointer: its own transparent, click-through window that
 * the bar moves over an element (lib/pilotWindow.ts). It draws a ring around
 * the element and its name, and never clicks.
 */
import { useEffect, useState } from "react";
import type { PointerMessage } from "../../lib/pilotWindow";
import { LABEL_H } from "../../lib/pilotWindow";
import { cn } from "../../lib/cn";

export function PilotPointer() {
  // Bumped per point, so the ring settles in again on each new target.
  const [shown, setShown] = useState<(PointerMessage & { n: number }) | null>(null);

  useEffect(() => {
    let off: (() => void) | undefined;
    let n = 0;
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<PointerMessage>("pilot:point", (e) => setShown({ ...e.payload, n: ++n })).then((u) => (off = u)),
    );
    return () => off?.();
  }, []);

  if (!shown) return null;
  const { ring, label, labelAbove, asking } = shown;
  return (
    <div
      className={cn("flex h-screen w-screen select-none flex-col items-center", labelAbove && "flex-col-reverse")}
      aria-live="polite"
    >
      <div
        key={shown.n}
        style={{ width: ring.w, height: ring.h }}
        className={cn(
          "shrink-0 animate-ring-in rounded-[10px] border-[2.5px] motion-reduce:animate-none",
          // A paper halo keeps the ring visible on dark and light apps alike.
          "outline outline-2 outline-paper/90",
          asking ? "border-warning" : "border-ink",
        )}
      />
      <div className="flex w-full justify-center" style={{ height: LABEL_H }}>
        <span
          className={cn(
            "mt-1.5 max-w-full self-start truncate rounded-lg px-2 py-0.5 text-[12px] font-medium shadow-pop",
            labelAbove && "mb-1.5 mt-0 self-end",
            asking ? "bg-warning text-warning-fg" : "bg-ink text-paper",
          )}
          title={label}
        >
          {label}
        </span>
      </div>
    </div>
  );
}
