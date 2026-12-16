import { useCallback, useEffect, useRef, useState } from "react";
import { api, type HomeWidget } from "../../lib/api";
import { useApp } from "../../lib/store";
import { useResolvedTheme } from "../../lib/theme";
import interFont from "@fontsource-variable/inter/files/inter-latin-wght-normal.woff2?url";

/** Opens a new chat with the request started, so the user only adds the words. */
export function startChat(text: string) {
  useApp.setState({ starterDraft: text });
  useApp.getState().openLanding();
}

/** Messages a widget page may send through its `window.zwork` bridge (see sidecar widgets.rs). */
type BridgeMsg =
  | { zwork: 1; type: "height"; height: number }
  | { zwork: 1; type: "save"; state: unknown }
  | { zwork: 1; type: "quotes"; id: number; symbols: unknown };

/** Tokens a widget page's house style reads (sidecar widgets.rs HOUSE_CSS). */
const TOKENS = ["paper", "paper-raised", "paper-sunken", "ink", "ink-soft", "ink-muted", "ink-faint", "line", "line-soft", "line-strong", "accent", "success", "warning", "error", "info"];

// The app's font, as bytes: a widget page may not fetch anything, so it gets them by message.
let fontBytes: Promise<ArrayBuffer | null> | null = null;
const loadFont = () => (fontBytes ??= fetch(interFont).then((r) => r.arrayBuffer(), () => null));

/** Sends the app's current colours (any scheme, light or dark) and font into a widget frame. */
async function sendTheme(frame: HTMLIFrameElement) {
  const css = getComputedStyle(document.documentElement);
  const tokens = Object.fromEntries(TOKENS.map((t) => [t, css.getPropertyValue(`--${t}`).trim()]));
  const dark = document.documentElement.classList.contains("dark");
  frame.contentWindow?.postMessage({ zwork: 1, type: "theme", dark, tokens, font: await loadFont() }, "*");
}

/** Ready-made starts for a widget. Each opens a chat; the user finishes the request. */
export const TEMPLATES = [
  { label: "World clock", prompt: "Make a widget for my Home page: a world clock for New York, London and Tokyo." },
  { label: "Stocks I follow", prompt: "Make a widget for my Home page: my stocks with today's price and change. The tickers are " },
  { label: "Habit tracker", prompt: "Make a widget for my Home page: a habit tracker for this week, one tick a day. The habits are " },
  { label: "Countdown", prompt: "Make a widget for my Home page: a countdown to " },
  { label: "Focus timer", prompt: "Make a widget for my Home page: a 25-minute focus timer with start, pause and reset." },
];

export const NEW_WIDGET = "Make a widget for my Home page: ";

/** The user's own widgets, made and changed from chat. Polled, so one the agent just made shows up. */
export function useWidgets() {
  const [widgets, setWidgets] = useState<HomeWidget[] | null>(null);

  const load = useCallback(() => {
    api.listWidgets().then((r) => setWidgets(r.widgets), () => setWidgets((w) => w ?? []));
  }, []);

  useEffect(() => {
    load();
    const id = setInterval(load, 15_000);
    return () => clearInterval(id);
  }, [load]);

  const remove = useCallback(
    async (id: string) => {
      setWidgets((ws) => ws?.filter((w) => w.id !== id) ?? null);
      await api.deleteWidget(id).catch(() => {});
      load();
    },
    [load],
  );

  return { widgets, remove, reload: load };
}

/** One widget page, sandboxed, sized by what it reports and dressed in the app's theme. */
export function WidgetFrame({ widget }: { widget: HomeWidget }) {
  const [height, setHeight] = useState(160);
  const frame = useRef<HTMLIFrameElement>(null);
  // The frame matches the app's theme, which may differ from the OS one; a
  // mismatch would paint the frame an opaque white or black.
  const scheme = useResolvedTheme();

  useEffect(() => {
    function onMessage(e: MessageEvent) {
      const f = frame.current;
      const m = e.data as BridgeMsg;
      if (!f || e.source !== f.contentWindow || !m || m.zwork !== 1) return;
      if (m.type === "height") {
        setHeight(Math.min(640, Math.max(48, Math.ceil(Number(m.height) || 0))));
      } else if (m.type === "save") {
        void api.saveWidgetState(widget.id, m.state);
      } else if (m.type === "quotes") {
        const symbols = (Array.isArray(m.symbols) ? m.symbols : []).filter((s): s is string => typeof s === "string").slice(0, 20);
        const reply = (data: unknown) => f.contentWindow?.postMessage({ zwork: 1, reply: m.id, data }, "*");
        if (symbols.length === 0) reply([]);
        else api.financeQuotes(symbols).then(reply, () => reply([]));
      }
    }
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [widget.id]);

  // A colour scheme change keeps light/dark but swaps every token.
  useEffect(() => {
    const obs = new MutationObserver(() => frame.current && void sendTheme(frame.current));
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "style"] });
    return () => obs.disconnect();
  }, []);

  return (
    <iframe
      ref={frame}
      title={widget.title}
      src={api.widgetPageUrl(widget.id, widget.updated_at, scheme)}
      // No allow-same-origin: the page can't reach the app, the sidecar or the user's data.
      sandbox="allow-scripts"
      onLoad={(e) => void sendTheme(e.currentTarget)}
      className="block w-full border-0"
      style={{ height, colorScheme: scheme }}
    />
  );
}
