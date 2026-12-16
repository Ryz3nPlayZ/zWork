import { useEffect, useState } from "react";
import { Square } from "lucide-react";
import { cn } from "../../lib/cn";
import { stopRecording, useRecorder } from "../../lib/meetingRecorder";
import { useApp } from "../../lib/store";

/** "4:07" or "1:02:45" since `startedAt`, ticking every second. */
export function useElapsed(startedAt: number | null): string {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!startedAt) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [startedAt]);
  if (!startedAt) return "0:00";
  const s = Math.max(0, Math.floor((now - startedAt) / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** The live light. It breathes, and holds still for people who turn motion off. */
export function RecordingDot({ className }: { className?: string }) {
  return (
    <span
      aria-hidden
      className={cn("inline-block h-2 w-2 shrink-0 rounded-full bg-error animate-typing motion-reduce:animate-none", className)}
    />
  );
}

/**
 * Shown on every page while a meeting is being recorded: in the sidebar, or
 * beside the sidebar button when the sidebar is closed. Clicking it opens
 * Meetings; Stop ends the recording from wherever the person is.
 */
export function RecordingIndicator({ compact = false }: { compact?: boolean }) {
  const rec = useRecorder();
  const elapsed = useElapsed(rec.startedAt);
  if (rec.phase !== "recording" && rec.phase !== "stopping") return null;
  const stopping = rec.phase === "stopping";
  return (
    <div
      role="status"
      aria-label={stopping ? "Stopping the recording" : `Recording a meeting, ${elapsed}`}
      data-testid="recording-indicator"
      className={cn(
        "flex items-center rounded-lg border border-error/30 bg-error/10 text-error animate-fade-in",
        compact ? "h-7 gap-1 pl-2 pr-0.5" : "h-9 gap-2 pl-2.5 pr-1",
      )}
    >
      <button
        type="button"
        onClick={() => useApp.getState().setView("meetings")}
        className="press ring-focus flex min-w-0 flex-1 items-center gap-2 rounded-md text-left"
      >
        <RecordingDot />
        {!compact && <span className="truncate text-[12.5px] font-medium">{stopping ? "Stopping…" : "Recording"}</span>}
        <span className="ml-auto text-[12px] font-medium tabular-nums">{elapsed}</span>
      </button>
      <button
        type="button"
        aria-label="Stop recording"
        title="Stop recording"
        disabled={stopping}
        onClick={() => void stopRecording()}
        className={cn(
          "press ring-focus inline-flex shrink-0 items-center justify-center gap-1 font-medium transition-colors hover:bg-error/15 disabled:opacity-40",
          // inner radius = the pill's 8px less the gap around the button
          compact ? "h-6 w-6 rounded-md" : "h-7 rounded px-2 text-[12px]",
        )}
      >
        <Square className="h-3 w-3 fill-current" aria-hidden />
        {!compact && "Stop"}
      </button>
    </div>
  );
}
