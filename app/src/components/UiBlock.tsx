// A ```ui block in a reply: cards, stat tiles, tables, lists and choices the
// person can tap. One JSON object per line, so each piece shows the moment its
// line has streamed in (idea from thesysdev/openui, MIT).
import { useEffect, useState } from "react";
import { Check, Image as ImageIcon } from "lucide-react";
import { api } from "../lib/api";
import { isGroupChat, useApp } from "../lib/store";
import { Button } from "./page/Page";

/** A place, product or person: a card with a link, its page's picture and a few facts. */
export type Pick = { title: string; text?: string; meta?: string; tags?: string[]; url?: string };

type Line =
  | ({ type: "card" } & Pick)
  | { type: "stat"; label: string; value: string; note?: string }
  | { type: "table"; columns: string[] }
  | { type: "row"; cells: string[] }
  | { type: "item"; text: string; note?: string }
  | { type: "choice"; text: string };

export type UiPart =
  | { kind: "card"; title: string; text?: string }
  | { kind: "picks"; items: Pick[] }
  | { kind: "stats"; items: { label: string; value: string; note?: string }[] }
  | { kind: "table"; columns: string[]; rows: string[][] }
  | { kind: "list"; items: { text: string; note?: string }[] }
  | { kind: "choices"; items: string[] };

const str = (v: unknown): v is string => typeof v === "string" && v.trim() !== "";
const strs = (v: unknown): v is string[] => Array.isArray(v) && v.length > 0 && v.every((x) => typeof x === "string" || typeof x === "number");

function readLine(raw: string): Line | null {
  let o: any;
  try {
    o = JSON.parse(raw);
  } catch {
    return null; // a line still streaming in, or one the model got wrong
  }
  if (!o || typeof o !== "object") return null;
  const note = str(o.note) || typeof o.note === "number" ? String(o.note) : undefined;
  switch (o.type) {
    case "card":
      return str(o.title)
        ? {
            type: "card",
            title: o.title,
            text: str(o.text) ? o.text : undefined,
            ...(str(o.meta) && { meta: o.meta }),
            ...(strs(o.tags) && { tags: o.tags.map(String).slice(0, 4) }),
            ...(str(o.url) && /^https?:\/\//i.test(o.url.trim()) && { url: o.url.trim() }),
          }
        : null;
    case "stat": return str(o.label) && (str(o.value) || typeof o.value === "number") ? { type: "stat", label: o.label, value: String(o.value), note } : null;
    case "table": return strs(o.columns) ? { type: "table", columns: o.columns.map(String) } : null;
    case "row": return strs(o.cells) ? { type: "row", cells: o.cells.map(String) } : null;
    case "item": return str(o.text) ? { type: "item", text: o.text, note } : null;
    case "choice": return str(o.text) ? { type: "choice", text: o.text.trim() } : null;
    default: return null;
  }
}

/** Lines in order, with neighbours of a kind grouped: stats into one row of tiles, rows under their table, and so on. */
export function parseUi(code: string): UiPart[] {
  const out: UiPart[] = [];
  for (const raw of code.split("\n")) {
    const l = raw.trim() && readLine(raw.trim());
    if (!l) continue;
    const prev = out[out.length - 1];
    if (l.type === "card" && (l.url || l.meta || l.tags)) {
      const { type: _, ...pick } = l;
      prev?.kind === "picks" ? prev.items.push(pick) : out.push({ kind: "picks", items: [pick] });
    } else if (l.type === "card") out.push({ kind: "card", title: l.title, text: l.text });
    else if (l.type === "stat") prev?.kind === "stats" ? prev.items.push(l) : out.push({ kind: "stats", items: [l] });
    else if (l.type === "table") out.push({ kind: "table", columns: l.columns, rows: [] });
    else if (l.type === "row") prev?.kind === "table" ? prev.rows.push(l.cells) : out.push({ kind: "table", columns: [], rows: [l.cells] });
    else if (l.type === "item") prev?.kind === "list" ? prev.items.push(l) : out.push({ kind: "list", items: [l] });
    else prev?.kind === "choices" ? prev.items.push(l.text) : out.push({ kind: "choices", items: [l.text] });
  }
  return out;
}

export function UiBlock({ code, open }: { code: string; open?: boolean }) {
  const parts = parseUi(code);
  if (!parts.length && !open) {
    return <pre className="my-3 max-h-48 overflow-auto whitespace-pre-wrap break-words rounded-xl border border-line px-4 py-3 font-mono text-[12px] text-ink-soft">{code}</pre>;
  }
  return (
    <div data-kind="ui-block" className="my-3 space-y-2">
      {parts.map((p, i) => <Part key={i} part={p} streaming={!!open} />)}
    </div>
  );
}

function Part({ part, streaming }: { part: UiPart; streaming: boolean }) {
  // Pieces fold in as they stream; the finished reply mounts fresh, so it must not replay this.
  const reveal = streaming ? "animate-fold-in motion-reduce:animate-none" : "";
  switch (part.kind) {
    case "card":
      return (
        <div className={`rounded-2xl border border-line bg-paper-raised px-4 py-3 ${reveal}`}>
          <div className="text-balance text-[13.5px] font-semibold text-ink">{part.title}</div>
          {part.text && <p className="mt-1 text-[13px] leading-relaxed text-ink-soft">{part.text}</p>}
        </div>
      );
    case "picks":
      return <Picks items={part.items} reveal={reveal} />;
    case "stats":
      return (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(9rem,1fr))] gap-2">
          {part.items.map((s, i) => (
            <div key={i} className={`min-w-0 rounded-xl border border-line bg-paper-raised px-3 py-2.5 ${reveal}`}>
              <div className="truncate text-[12px] text-ink-muted" title={s.label}>{s.label}</div>
              <div className="mt-0.5 truncate text-[18px] font-semibold tabular-nums text-ink" title={s.value}>{s.value}</div>
              {s.note && <div className="mt-0.5 text-[12px] text-ink-muted">{s.note}</div>}
            </div>
          ))}
        </div>
      );
    case "table": {
      const width = Math.max(part.columns.length, ...part.rows.map((r) => r.length));
      return (
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-[0.8667em]">
            {part.columns.length > 0 && (
              <thead>
                <tr>{Array.from({ length: width }, (_, i) => <th key={i} className="border border-line bg-ink/5 px-3 py-1.5 text-left font-semibold">{part.columns[i] ?? ""}</th>)}</tr>
              </thead>
            )}
            <tbody>
              {part.rows.map((r, i) => (
                <tr key={i} className={reveal}>
                  {Array.from({ length: width }, (_, j) => <td key={j} className="border border-line px-3 py-1.5 tabular-nums">{r[j] ?? ""}</td>)}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    case "list":
      return (
        <ul className="divide-y divide-line-soft rounded-xl border border-line bg-paper-raised">
          {part.items.map((it, i) => (
            <li key={i} className={`flex items-baseline justify-between gap-3 px-3 py-2 text-[13px] ${reveal}`}>
              <span className="min-w-0 text-ink">{it.text}</span>
              {it.note && <span className="shrink-0 text-[12px] tabular-nums text-ink-muted">{it.note}</span>}
            </li>
          ))}
        </ul>
      );
    case "choices":
      return <Choices items={part.items} streaming={streaming} reveal={reveal} />;
  }
}

/** A reply as text someone can paste or save: its cards, tiles, tables and choices written out, not their code. */
export function writtenOut(reply: string): string {
  const line = (...bits: (string | undefined)[]) => `- ${bits.filter(Boolean).join(", ")}`;
  return reply.replace(/^ {0,3}```ui[ \t]*\n([\s\S]*?)^ {0,3}```[ \t]*$/gm, (_, code: string) =>
    parseUi(code)
      .map((p) => {
        const row = (cells: string[]) => `| ${cells.join(" | ")} |`;
        switch (p.kind) {
          case "card": return [`**${p.title}**`, p.text].filter(Boolean).join("\n");
          case "picks": return p.items.map((i) => `- ${[i.url ? `[${i.title}](${i.url})` : i.title, i.meta, i.text, i.tags?.join(", ")].filter(Boolean).join(". ")}`).join("\n");
          case "stats": return p.items.map((s) => line(`${s.label}: ${s.value}`, s.note)).join("\n");
          case "table": return [...(p.columns.length ? [row(p.columns), row(p.columns.map(() => "---"))] : []), ...p.rows.map(row)].join("\n");
          case "list": return p.items.map((i) => line(i.text, i.note)).join("\n");
          case "choices": return p.items.map((c) => line(c)).join("\n");
        }
      })
      .join("\n\n"),
  );
}

/** Kept for as long as the window is open: a reply is drawn again when it finishes and when its chat is reopened. */
const pictures = new Map<string, Promise<string | null>>();

function usePictures(urls: string[]): Record<string, string | null> {
  const [found, setFound] = useState<Record<string, string | null>>({});
  const wanted = urls.join("\n");
  useEffect(() => {
    let gone = false;
    for (const url of wanted ? wanted.split("\n") : []) {
      if (!pictures.has(url)) pictures.set(url, api.pagePicture(url));
      void pictures.get(url)!.then((src) => !gone && setFound((f) => ({ ...f, [url]: src })));
    }
    return () => {
      gone = true;
    };
  }, [wanted]);
  return found;
}

/** Cards side by side; more than fit scroll sideways. */
function Picks({ items, reveal }: { items: Pick[]; reveal: string }) {
  const found = usePictures(items.flatMap((p) => p.url ?? []));
  // Many sites share no picture. Unless one of these does, the row goes without instead of showing empty frames.
  const framed = items.some((p) => p.url && found[p.url] !== null);
  return (
    <ul className="-m-1 flex gap-2 overflow-x-auto p-1">
      {items.map((p, i) => {
        const src = p.url ? found[p.url] : null;
        const body = (
          <>
            {framed && (
              <span className="flex aspect-[4/3] items-center justify-center bg-ink/5 text-ink-faint">
                {src ? <img src={src} alt="" className="h-full w-full object-cover" /> : src === null && <ImageIcon aria-hidden className="h-5 w-5" strokeWidth={1.5} />}
              </span>
            )}
            <span className="flex flex-1 flex-col gap-1 px-3 py-2.5">
              <span className="line-clamp-2 text-[13.5px] font-semibold leading-snug text-ink" title={p.title}>{p.title}</span>
              {p.meta && <span className="text-[12px] tabular-nums text-ink-muted">{p.meta}</span>}
              {p.text && <span className="line-clamp-4 text-[12.5px] leading-relaxed text-ink-soft" title={p.text}>{p.text}</span>}
              {p.tags && (
                <span className="mt-auto flex flex-wrap gap-1 pt-1">
                  {p.tags.map((t) => <span key={t} className="rounded-md bg-ink/5 px-1.5 py-0.5 text-[11.5px] text-ink-soft">{t}</span>)}
                </span>
              )}
            </span>
          </>
        );
        const look = "flex h-full flex-col overflow-hidden rounded-2xl border border-line bg-paper-raised";
        return (
          <li key={i} className={`w-[190px] max-w-[280px] shrink-0 grow ${reveal}`}>
            {p.url ? (
              <a href={p.url} target="_blank" rel="noreferrer" className={`${look} press ring-focus transition-colors duration-150 hover:border-line-strong`}>
                {body}
              </a>
            ) : (
              <div className={look}>{body}</div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** Tapping a choice sends it as the person's next message, the same as typing it. */
function Choices({ items, streaming, reveal }: { items: string[]; streaming: boolean; reveal: string }) {
  const [picked, setPicked] = useState<string | null>(null);
  // Only the newest finished reply's choices answer; tapping an older one would send a stale pick into the chat.
  const key = JSON.stringify(items[0]).slice(1, -1);
  const live = useApp((s) => {
    const chat = s.activeChatId ? s.chats[s.activeChatId] : undefined;
    const last = chat?.messages[chat.messages.length - 1];
    return !!chat && !chat.working && last?.role === "assistant" && last.content.includes(key);
  });
  const pick = (text: string) => {
    const s = useApp.getState();
    if (picked) return;
    setPicked(text);
    void (isGroupChat(s, s.activeChatId) ? s.sendGroup(text) : s.send(text));
  };
  return (
    <div role="group" aria-label="Choices" className="flex flex-wrap gap-2">
      {items.map((t, i) => (
        <Button
          key={i}
          className={`h-auto min-h-8 max-w-full shrink whitespace-normal py-1.5 text-left ${reveal}`}
          // The picked one stays at full strength so the answer reads clearly.
          disabled={picked === t ? false : streaming || !live || picked !== null}
          aria-disabled={picked === t || undefined}
          aria-pressed={picked === t}
          icon={picked === t ? <Check aria-hidden /> : undefined}
          onClick={() => pick(t)}
        >
          {t}
        </Button>
      ))}
    </div>
  );
}
