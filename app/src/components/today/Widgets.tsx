import { useCallback, useEffect, useRef, useState } from "react";
import { LayoutGrid, Pencil, Plus, X } from "lucide-react";
import { api, type HomeWidget } from "../../lib/api";
import { useApp } from "../../lib/store";
import { useResolvedTheme } from "../../lib/theme";
import interFont from "@fontsource-variable/inter/files/inter-latin-wght-normal.woff2?url";
import { Button, RowIconButton, SectionHeading } from "../page/Page";

/** Opens a new chat with the request started, so the user only adds the words. */
function startChat(text: string) {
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

/** The user's own widgets on Home, made and changed from chat. */
export function Widgets() {
  const [widgets, setWidgets] = useState<HomeWidget[] | null>(null);
  const [heights, setHeights] = useState<Record<string, number>>({});
  const [confirming, setConfirming] = useState<string | null>(null);
  const frames = useRef(new Map<string, HTMLIFrameElement>());
  // The frame matches the app's theme, which may differ from the OS one; a
  // mismatch would paint the frame an opaque white or black.
  const scheme = useResolvedTheme();

  const load = useCallback(() => {
    api.listWidgets().then((r) => setWidgets(r.widgets), () => setWidgets((w) => w ?? []));
  }, []);

  useEffect(() => {
    load();
    // A widget the agent just made or changed shows up without a reload.
    const id = setInterval(load, 15_000);
    return () => clearInterval(id);
  }, [load]);

  useEffect(() => {
    function onMessage(e: MessageEvent) {
      const entry = [...frames.current].find(([, f]) => f.contentWindow === e.source);
      const m = e.data as BridgeMsg;
      if (!entry || !m || m.zwork !== 1) return;
      const [id, frame] = entry;
      if (m.type === "height") {
        setHeights((h) => ({ ...h, [id]: Math.min(640, Math.max(48, Math.ceil(Number(m.height) || 0))) }));
      } else if (m.type === "save") {
        void api.saveWidgetState(id, m.state);
      } else if (m.type === "quotes") {
        const symbols = (Array.isArray(m.symbols) ? m.symbols : []).filter((s): s is string => typeof s === "string").slice(0, 20);
        const reply = (data: unknown) => frame.contentWindow?.postMessage({ zwork: 1, reply: m.id, data }, "*");
        if (symbols.length === 0) reply([]);
        else api.financeQuotes(symbols).then(reply, () => reply([]));
      }
    }
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, []);

  // A colour scheme change keeps light/dark but swaps every token.
  useEffect(() => {
    const obs = new MutationObserver(() => frames.current.forEach((f) => void sendTheme(f)));
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "style"] });
    return () => obs.disconnect();
  }, []);

  async function remove(id: string) {
    setConfirming(null);
    await api.deleteWidget(id);
    load();
  }

  if (widgets === null) return null;

  return (
    <section>
      <SectionHeading
        title="Your widgets"
        count={widgets.length || undefined}
        description={widgets.length > 0 ? "Ask in chat to change one, or to add another." : undefined}
        action={
          widgets.length > 0 ? (
            <Button icon={<Plus />} onClick={() => startChat("Make a widget for my Home page: ")}>
              New widget
            </Button>
          ) : undefined
        }
      />
      {widgets.length === 0 ? (
        <div className="flex flex-wrap items-center gap-3 rounded-2xl border border-dashed border-line-strong px-4 py-4">
          <LayoutGrid className="h-4 w-4 shrink-0 text-ink-faint" />
          <p className="min-w-0 flex-1 text-[12.5px] text-ink-muted">
            Describe a widget in chat and zWork puts it here: a world clock, a countdown to a trip with a packing list, a habit tracker, your stocks.
          </p>
          <Button icon={<Plus />} onClick={() => startChat("Make a widget for my Home page: ")}>
            New widget
          </Button>
        </div>
      ) : (
        <ul className="grid items-start gap-3 sm:grid-cols-2">
          {widgets.map((w) => (
            <li key={w.id} className="group overflow-hidden rounded-2xl border border-line bg-paper-raised">
              <div className="flex items-center gap-1 py-1.5 pl-3.5 pr-1.5">
                <span className="min-w-0 flex-1 truncate text-[12.5px] font-semibold text-ink">{w.title}</span>
                {confirming === w.id ? (
                  <>
                    <Button variant="danger" onClick={() => void remove(w.id)}>
                      Remove
                    </Button>
                    <Button onClick={() => setConfirming(null)}>Keep</Button>
                  </>
                ) : (
                  <>
                    <RowIconButton label={`Change ${w.title}`} onClick={() => startChat(`Change my "${w.title}" widget (id ${w.id}): `)}>
                      <Pencil />
                    </RowIconButton>
                    <RowIconButton label={`Remove ${w.title}`} onClick={() => setConfirming(w.id)}>
                      <X />
                    </RowIconButton>
                  </>
                )}
              </div>
              <iframe
                ref={(el) => {
                  if (el) frames.current.set(w.id, el);
                  else frames.current.delete(w.id);
                }}
                title={w.title}
                src={api.widgetPageUrl(w.id, w.updated_at, scheme)}
                // No allow-same-origin: the page can't reach the app, the sidecar or the user's data.
                sandbox="allow-scripts"
                onLoad={(e) => void sendTheme(e.currentTarget)}
                className="block w-full border-0"
                style={{ height: heights[w.id] ?? 160, colorScheme: scheme }}
              />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
