import { Fragment, useMemo, useRef, type ReactNode } from "react";
import type { CrewMember } from "../../lib/api";
import type { Chat, Message } from "../../lib/store";
import { useResolvedTheme } from "../../lib/theme";
import { dividerLabel, memberInk, needsDivider, type GroupSlot } from "./groupThread";

/** Who is replying right now: the store's list when it has one, else the member who is answering. */
function replyingIds(chat: Chat): string[] {
  const list = (chat as Chat & { replying?: string[] }).replying;
  if (list) return list;
  if (!chat.working) return [];
  const last = [...chat.messages].reverse().find((m) => m.role === "assistant");
  return last?.speaker ? [last.speaker] : [];
}

const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** "Max is replying", "Max and Pip are replying", "Max, Pip and Dara are replying". */
function ReplyingLine({ names }: { names: { id: string; name: string; ink: string }[] }) {
  return (
    <p role="status" aria-live="polite" data-testid="group-replying" className="min-h-5 pl-[38px] text-[12px] leading-5 text-ink-muted">
      {names.length > 0 && (
        <span className="animate-fade-in motion-reduce:animate-none">
          {names.map((n, i) => (
            <Fragment key={n.id}>
              {i > 0 && (i === names.length - 1 ? " and " : ", ")}
              <span className="font-medium" style={{ color: n.ink }}>{n.name}</span>
            </Fragment>
          ))}
          {names.length === 1 ? " is replying" : " are replying"}
        </span>
      )}
    </p>
  );
}

/**
 * A crew group chat's messages as a thread of bubbles: yours on the right, each member's on the left.
 * Messages from the same speaker cluster; a quiet time divider sits between clusters.
 * `renderMessage` draws one message (the chat's usual Message, given its place in the thread).
 */
export function GroupThread({
  chat,
  members,
  renderMessage,
}: {
  chat: Chat;
  members: CrewMember[];
  renderMessage: (m: Message, index: number, slot: GroupSlot) => ReactNode;
}) {
  useResolvedTheme(); // re-reads the colours when the theme changes
  const paper = css("--paper");
  const ink = css("--ink");
  // What was already here when the chat opened doesn't animate; only what arrives after.
  const initial = useRef<Set<string> | null>(null);
  if (!initial.current) initial.current = new Set(chat.messages.map((m) => m.id));
  const byId = useMemo(() => new Map(members.map((m) => [m.id, m])), [members]);
  const cache = useRef(new Map<string, GroupSlot>());

  const rows = useMemo(() => {
    type Row = { m: Message; idx: number; kind: "system" | "me" | "them"; who: string; divider: string | null };
    const out: Row[] = [];
    let prevTs: number | null = null;
    chat.messages.forEach((m, idx) => {
      if (m.role === "assistant" && m.parts.length === 0) return; // nothing to show yet
      const kind = (m.role as string) === "system" ? "system" : m.role === "user" ? "me" : "them";
      const divider = kind !== "system" && needsDivider(prevTs, m.createdAt) ? dividerLabel(m.createdAt) : null;
      out.push({ m, idx, kind, who: kind === "them" ? m.speaker ?? "?" : kind, divider });
      if (m.createdAt) prevTs = m.createdAt;
    });
    return out;
  }, [chat.messages]);

  const replying = replyingIds(chat).flatMap((id) => byId.get(id) ?? []);

  return (
    <div className="flex flex-col" data-testid="group-thread">
      {rows.map((row, i) => {
        const prev = rows[i - 1];
        const next = rows[i + 1];
        const joinsPrev = !!prev && prev.kind !== "system" && row.kind !== "system" && prev.who === row.who && !row.divider;
        const joinsNext = !!next && next.kind !== "system" && row.kind !== "system" && next.who === row.who && !next.divider;
        const gap = i === 0 ? "" : joinsPrev ? "mt-0.5" : row.divider || row.kind === "system" || prev?.kind === "system" ? "mt-2" : "mt-3.5";
        let slot: GroupSlot | undefined;
        if (row.kind !== "system") {
          const next: GroupSlot = {
            side: row.kind === "me" ? "me" : "them",
            member: row.kind === "them" ? byId.get(row.who) : undefined,
            members,
            first: !joinsPrev,
            last: !joinsNext,
            arrive: !initial.current!.has(row.m.id),
            paper,
            ink,
          };
          const old = cache.current.get(row.m.id);
          // The same slot object when nothing about it changed, so earlier messages don't re-render on every streamed word.
          slot =
            old && old.side === next.side && old.member === next.member && old.members === next.members && old.first === next.first && old.last === next.last && old.arrive === next.arrive && old.paper === next.paper && old.ink === next.ink
              ? old
              : next;
          cache.current.set(row.m.id, slot);
        }
        return (
          <Fragment key={row.m.id}>
            {row.divider && (
              <p data-testid="group-divider" className={`text-center text-[11.5px] leading-4 text-ink-muted ${i === 0 ? "" : "mt-5"} mb-1.5`}>
                {row.divider}
              </p>
            )}
            {row.kind === "system" ? (
              <p data-testid="group-note" className={`${gap} text-center text-[12px] leading-5 text-ink-muted`}>{row.m.content}</p>
            ) : (
              <div className={gap}>{renderMessage(row.m, row.idx, slot!)}</div>
            )}
          </Fragment>
        );
      })}
      <div className="mt-3">
        <ReplyingLine names={replying.map((m) => ({ id: m.id, name: m.name, ink: memberInk(m.color, paper) }))} />
      </div>
    </div>
  );
}
