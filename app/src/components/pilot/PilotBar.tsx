/**
 * Quick control's bar: its own small window, opened by a shortcut from any
 * app. Type or say what you want. "Show me" rings where to click and never
 * clicks; "Do it" works in the app in front, asking here before anything
 * that sends, deletes, pays or closes (the backend's safety gate).
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { Loader2, Mic, MousePointerClick, Square } from "lucide-react";
import { answerPilot, runPilot, stopPilot, type PilotEvent, type PilotFrame, type PilotMode } from "../../lib/api";
import { dictationSupported, useDictation } from "../../lib/dictation";
import { hidePointer, showPointer } from "../../lib/pilotWindow";
import { cn } from "../../lib/cn";
import { Button, Segmented } from "../page/Page";
import { IconButton } from "../IconButton";

const MODE_KEY = "zwork.pilot.mode";
/** The window: the card plus room for its shadow. */
const WIDTH = 584;

type Line =
  | { kind: "step" | "answer" | "problem"; text: string }
  | { kind: "point"; text: string; frame: PilotFrame | null };

type Ask = { id: string; action: string; reason: string; frame: PilotFrame | null };

const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

async function currentWindow() {
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow();
  } catch {
    return null;
  }
}

export function PilotBar() {
  const [text, setText] = useState("");
  const [mode, setMode] = useState<PilotMode>(() => (localStorage.getItem(MODE_KEY) === "act" ? "act" : "guide"));
  const [running, setRunning] = useState(false);
  const [status, setStatus] = useState("");
  const [lines, setLines] = useState<Line[]>([]);
  const [ask, setAsk] = useState<Ask | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const abortRef = useRef<AbortController | null>(null);
  const textRef = useRef(text);
  textRef.current = text;
  const askRef = useRef(ask);
  askRef.current = ask;

  const add = (l: Line) => setLines((ls) => [...ls, l].slice(-6));

  const onEvent = useCallback((e: PilotEvent) => {
    switch (e.type) {
      case "read":
        setStatus(e.window ? `Looking at ${e.app}: ${e.window}` : `Looking at ${e.app}`);
        break;
      case "step":
        add({ kind: "step", text: e.action });
        break;
      case "result":
        if (!e.ok) add({ kind: "problem", text: `${e.action} didn't work: ${e.message}` });
        break;
      case "blocked":
        add({ kind: "problem", text: `I won't do that: ${e.action}. ${capital(e.reason)}.` });
        break;
      case "ask":
        setAsk({ id: e.id, action: e.action, reason: e.reason, frame: e.frame });
        if (e.frame) void showPointer(e.frame, e.action, true);
        break;
      case "point":
        add({ kind: "point", text: e.label, frame: e.frame });
        break;
      case "say":
        add({ kind: "answer", text: e.text });
        break;
      case "done":
        if (e.text) add({ kind: "answer", text: e.text });
        break;
      case "error":
        add({ kind: "problem", text: e.message });
        break;
      case "end":
        // A ring left by a safety question shouldn't outlive the run.
        if (askRef.current) void hidePointer();
        setRunning(false);
        setStatus("");
        setAsk(null);
        abortRef.current = null;
        break;
    }
  }, []);

  // The first place to click is ringed as soon as it arrives; the others wait in the list.
  const firstPoint = lines.find((l): l is Extract<Line, { kind: "point" }> => l.kind === "point" && !!l.frame);
  useEffect(() => {
    if (firstPoint?.frame) void showPointer(firstPoint.frame, firstPoint.text);
  }, [firstPoint]);

  const start = (task: string) => {
    const t = task.trim();
    if (!t || running) return;
    void hidePointer();
    setLines([]);
    setAsk(null);
    setStatus("Reading the app in front");
    setRunning(true);
    const ac = new AbortController();
    abortRef.current = ac;
    void runPilot(t, mode, onEvent, ac.signal);
  };

  const stop = () => {
    void stopPilot();
    void hidePointer();
    // If the app doesn't answer the stop quickly, drop the connection: that ends it too.
    const ac = abortRef.current;
    setTimeout(() => {
      if (abortRef.current === ac) ac?.abort();
    }, 1500);
  };

  const answer = (allow: boolean) => {
    if (!ask) return;
    void answerPilot(ask.id, allow);
    setAsk(null);
    void hidePointer();
    if (!allow) setStatus("Stopping");
  };

  const close = async () => {
    void hidePointer();
    await (await currentWindow())?.hide().catch(() => {});
  };

  // Voice: what's heard lands in the box, and when you stop talking it runs.
  const voice = useDictation(
    () => textRef.current,
    (t) => setText(t),
  );
  const heard = useRef(false);
  const cancelled = useRef(false);
  useEffect(() => {
    const busy = voice.listening || voice.writing;
    if (busy) heard.current = true;
    else if (heard.current) {
      heard.current = false;
      // Esc while listening keeps the words in the box but doesn't run them.
      if (cancelled.current) cancelled.current = false;
      else start(textRef.current);
    }
    // start reads the latest mode and state on each render
  }, [voice.listening, voice.writing]);

  // After a safety question, and when a run ends, the box gets the keyboard back.
  // (The question itself focuses Stop: going ahead takes a deliberate choice.)
  useEffect(() => {
    if (!ask && !running) inputRef.current?.focus();
  }, [!!ask, running]);

  // Esc: no to a question, then stop a run, then close the bar.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      if (voice.listening) {
        cancelled.current = true;
        voice.stop();
      }
      else if (ask) answer(false);
      else if (running) stop();
      else void close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // The shortcut from any app: come to the front with the box ready.
  useEffect(() => {
    let off: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) => listen("pilot-summon", () => inputRef.current?.focus()))
      .then((u) => (off = u))
      .catch(() => {});
    return () => off?.();
  }, []);

  // The window hugs the card, so nothing invisible covers the app below.
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      void (async () => {
        const w = await currentWindow();
        if (!w) return;
        const { LogicalSize } = await import("@tauri-apps/api/dpi");
        await w.setSize(new LogicalSize(WIDTH, Math.ceil(el.getBoundingClientRect().height))).catch(() => {});
      })();
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const pickMode = (m: PilotMode) => {
    setMode(m);
    localStorage.setItem(MODE_KEY, m);
    inputRef.current?.focus();
  };

  return (
    <div ref={rootRef} className="p-3" data-testid="pilot-bar">
      <div className="rounded-2xl border border-line bg-paper-raised shadow-pop">
        <form
          className="flex items-center gap-2 p-2"
          onSubmit={(e) => {
            e.preventDefault();
            start(text);
          }}
        >
          {dictationSupported && (
            <IconButton
              icon={<Mic />}
              label={voice.listening ? "Stop listening" : "Say it"}
              active={voice.listening}
              disabled={running || voice.writing}
              onClick={() => (voice.listening ? voice.stop() : voice.start())}
              className="disabled:cursor-not-allowed disabled:opacity-40"
            />
          )}
          <input
            ref={inputRef}
            value={text}
            onChange={(e) => setText(e.target.value)}
            disabled={running}
            autoFocus
            aria-label="What should zWork do?"
            placeholder={
              voice.listening ? "Listening…" : mode === "guide" ? "Ask where something is" : "Say what to do in this app"
            }
            className="h-8 min-w-0 flex-1 bg-transparent text-[14px] text-ink outline-none placeholder:text-ink-faint disabled:opacity-60"
          />
          {running ? (
            <Button icon={<Square />} onClick={stop} aria-label="Stop" title="Stop (Esc)">
              Stop
            </Button>
          ) : (
            <Segmented
              label="What zWork does"
              value={mode}
              onChange={pickMode}
              options={[
                { value: "guide", label: "Show me" },
                { value: "act", label: "Do it" },
              ]}
            />
          )}
        </form>

        {(running || lines.length > 0 || ask) && (
          <div className="animate-fold-in border-t border-line-soft px-3 py-2.5 motion-reduce:animate-none" aria-live="polite">
            <ul className="flex flex-col gap-1.5">
              {lines.map((l, i) => (
                <li key={i} className="flex min-w-0 items-start gap-2 text-[13px]">
                  {l.kind === "point" ? (
                    <button
                      type="button"
                      disabled={!l.frame}
                      onClick={() => l.frame && void showPointer(l.frame, l.text)}
                      className="press ring-focus -mx-1 flex min-w-0 items-center gap-2 rounded-md px-1 text-left text-ink hover:bg-state-hover disabled:cursor-default disabled:hover:bg-transparent"
                      title={l.frame ? "Show it again" : "Not on screen right now"}
                    >
                      <MousePointerClick className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden />
                      <span className="truncate">{l.text}</span>
                    </button>
                  ) : (
                    <span
                      className={cn(
                        "min-w-0 break-words",
                        l.kind === "step" && "text-ink-muted",
                        l.kind === "answer" && "text-ink",
                        l.kind === "problem" && "text-ink",
                      )}
                    >
                      {l.kind === "problem" && (
                        <span className="mr-1.5 inline-block h-1.5 w-1.5 -translate-y-px rounded-full bg-warning align-middle" aria-hidden />
                      )}
                      {l.text}
                    </span>
                  )}
                </li>
              ))}
              {running && !ask && status && (
                <li className="flex items-center gap-2 text-[13px] text-ink-muted">
                  <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" aria-hidden />
                  <span className="truncate">{status}</span>
                </li>
              )}
            </ul>

            {ask && (
              <div
                role="alertdialog"
                aria-label="Check before this step"
                className="mt-2.5 rounded border border-warning/40 bg-warning/10 p-3"
              >
                <p className="text-[13px] font-medium text-ink">{ask.action}?</p>
                <p className="mt-0.5 text-[12.5px] text-ink-soft">
                  {capital(ask.reason)}. zWork waits for you before doing it.
                </p>
                <div className="mt-2.5 flex justify-end gap-2">
                  <Button autoFocus onClick={() => answer(false)}>
                    Stop
                  </Button>
                  <Button variant="primary" onClick={() => answer(true)}>
                    Go ahead
                  </Button>
                </div>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
