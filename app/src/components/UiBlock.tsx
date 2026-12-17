// A ```ui block in a reply: cards, stat tiles, tables, lists and choices the
// person can tap. One JSON object per line, so each piece shows the moment its
// line has streamed in (idea from thesysdev/openui, MIT).
import { useState } from "react";
import { Check } from "lucide-react";
import { isGroupChat, useApp } from "../lib/store";
import { Button } from "./page/Page";

type Line =
  | { type: "card"; title: string; text?: string }
  | { type: "stat"; label: string; value: string; note?: string }
  | { type: "table"; columns: string[] }
  | { type: "row"; cells: string[] }
  | { type: "item"; text: string; note?: string }
  | { type: "choice"; text: string };

export type UiPart =
  | { kind: "card"; title: string; text?: string }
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
    case "card": return str(o.title) ? { type: "card", title: o.title, text: str(o.text) ? o.text : undefined } : null;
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
    if (l.type === "card") out.push({ kind: "card", title: l.title, text: l.text });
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
