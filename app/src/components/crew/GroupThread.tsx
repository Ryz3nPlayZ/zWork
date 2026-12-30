import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { CrewMember } from "../../lib/api";
import type { Chat, Message } from "../../lib/store";
import { useResolvedTheme } from "../../lib/theme";
import { NewestFirst } from "../NewestFirst";
import { CrewAvatar } from "./CrewAvatar";
import { dividerLabel, needsDivider, ROOM_PREFIX, roomMembers, type GroupSlot } from "./groupChat";

/** Who is replying right now: the store's list when it has one, else the member who is answering. */
function replyingIds(chat: Chat): string[] {
  const list = (chat as Chat & { replying?: string[] }).replying;
  if (list) return list;
  if (!chat.working) return [];
  const last = [...chat.messages].reverse().find((m) => m.role === "assistant");
  return last?.speaker ? [last.speaker] : [];
}

const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** Today's date, kept current while the thread stays open, so "Today" never goes stale past midnight. */
function useToday(): string {
  const [day, setDay] = useState(() => new Date().toDateString());
  useEffect(() => {
    const t = setInterval(() => setDay(new Date().toDateString()), 60_000);
    return () => clearInterval(t);
  }, []);
  return day;
}

const joinNames = (names: string[]) =>
  names.length <= 1 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;

/** A member who is replying and has no words on screen yet: their avatar and a bubble of three soft dots. */
function TypingBubble({ member }: { member: CrewMember }) {
  return (
    <div data-testid="group-typing" className="mt-0.5 flex items-end gap-2.5 animate-bubble-in motion-reduce:animate-none" title={`${member.name} is replying`}>
      <CrewAvatar member={member} size={28} working />
      <div
        aria-hidden
        className="flex h-[34px] items-center gap-1 rounded-[18px] border px-3.5"
        style={{
          backgroundColor: `color-mix(in srgb, ${member.color} 13%, rgb(var(--paper-raised)))`,
          borderColor: `color-mix(in srgb, ${member.color} 30%, rgb(var(--line)))`,
        }}
      >
        {[0, 1, 2].map((i) => (
          <span
            key={i}
            className="h-1.5 w-1.5 rounded-full bg-ink-muted animate-typing motion-reduce:animate-none motion-reduce:opacity-60"
            style={{ animationDelay: `${i * 160}ms` }}
          />
        ))}
      </div>
    </div>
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
  const theme = useResolvedTheme();
  // Read the page colours when the theme changes, not on every render.
  const { paper, ink } = useMemo(() => ({ paper: css("--paper"), ink: css("--ink") }), [theme]); // eslint-disable-line react-hooks/exhaustive-deps
  const today = useToday();
  // What was already here when the chat opened doesn't animate; only what arrives after.
  const initial = useRef<Set<string> | null>(null);
  if (!initial.current) initial.current = new Set(chat.messages.map((m) => m.id));
  // In a shared chat, people on other computers and their crew sit alongside yours.
  const others = useMemo(() => roomMembers(chat.messages), [chat.messages]);
  const othersKey = others.map((m) => m.id).join("\n");
  const everyone = useMemo(() => (others.length ? [...members, ...others] : members), [members, othersKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const byId = useMemo(() => new Map(everyone.map((m) => [m.id, m])), [everyone]);
  const cache = useRef(new Map<string, GroupSlot>());

  const rows = useMemo(() => {
    type Row = { m: Message; idx: number; kind: "system" | "me" | "them"; who: string; divider: string | null };
    const out: Row[] = [];
    let prevTs: number | null = null;
    chat.messages.forEach((m, idx) => {
      if (m.role === "assistant" && m.parts.length === 0) return; // nothing to show yet
      const remote = !!m.speaker?.startsWith(ROOM_PREFIX);
      const kind = (m.role as string) === "system" ? "system" : m.role === "user" && !remote ? "me" : "them";
      const divider = kind !== "system" && needsDivider(prevTs, m.createdAt) ? dividerLabel(m.createdAt, Date.now()) : null;
      out.push({ m, idx, kind, who: kind === "them" ? m.speaker ?? "?" : kind, divider });
      if (m.createdAt) prevTs = m.createdAt;
    });
    return out;
  }, [chat.messages, today]);

  const replying = replyingIds(chat).flatMap((id) => byId.get(id) ?? []);
  // Dots only until their reply shows up; from then on the reply itself carries the status ("Searching the web…"),
  // so a member never shows twice.
  const last = chat.messages[chat.messages.length - 1];
  const showsUp = (id: string) => !!last && last.role === "assistant" && last.speaker === id && last.parts.length > 0;
  const typing = replying.filter((m) => !showsUp(m.id));
  // "Seen by": who has answered (or is answering) since your last message.
  const lastMine = rows.map((r) => r.kind).lastIndexOf("me");
  const seenBy =
    lastMine < 0
      ? []
      : everyone.filter(
          (m) => rows.slice(lastMine + 1).some((r) => r.kind === "them" && r.who === m.id) || replying.includes(m),
        );

  return (
    <div className="flex flex-col" data-testid="group-thread">
      <NewestFirst count={rows.length}>
      {(i) => {
        const row = rows[i];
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
            members: everyone,
            first: !joinsPrev,
            last: !joinsNext,
            arrive: !initial.current!.has(row.m.id),
            paper,
            ink,
          };
          const old = cache.current.get(row.m.id);
          // The same slot object when nothing about it changed. With the store reusing unchanged message objects, the memoised
          // Message then skips earlier messages while a reply streams in.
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
            {i === lastMine && seenBy.length > 0 && (
              <p data-testid="group-seen" className="mt-1 text-right text-[11.5px] leading-4 text-ink-muted">
                Seen by {joinNames(seenBy.map((m) => m.name.trim().split(/\s+/)[0]))}
              </p>
            )}
          </Fragment>
        );
      }}
      </NewestFirst>
      {typing.length > 0 && (
        <div className="mt-3 flex flex-col gap-1.5">
          {typing.map((m) => (
            <TypingBubble key={m.id} member={m} />
          ))}
        </div>
      )}
      <p role="status" aria-live="polite" data-testid="group-replying" className="sr-only">
        {replying.length > 0 && `${joinNames(replying.map((m) => m.name))} ${replying.length === 1 ? "is" : "are"} replying`}
      </p>
    </div>
  );
}
