import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { CrewMember } from "../../lib/api";
import { useApp } from "../../lib/store";
import { cn } from "../../lib/cn";
import { menuPlacement } from "../../lib/menu";
import { CrewAvatar } from "./CrewAvatar";
import { filterMembers, findMention, mentionName, roomMembers } from "./groupChat";

/**
 * "@" in the composer of a group chat: a small menu of the members. Arrow keys and Enter (or Tab) pick,
 * Esc closes, a click picks. Typing "@name" by hand works the same without it.
 *
 *   const mention = useMentionPicker({ value, setValue, areaRef, members });
 *   // in the textarea's onKeyDown: if (mention.onKeyDown(e)) return;
 *   // inside the composer's relative wrapper: {mention.menu}
 */
export function useMentionPicker({
  value,
  setValue,
  areaRef,
  members,
  composing = false,
}: {
  value: string;
  setValue: (v: string) => void;
  areaRef: RefObject<HTMLTextAreaElement>;
  members: CrewMember[];
  /** The composer is mid-IME (an input method is choosing characters): keys belong to it. */
  composing?: boolean;
}): { menu: ReactNode; open: boolean; onKeyDown: (e: KeyboardEvent<HTMLTextAreaElement>) => boolean } {
  const [caretTick, setCaretTick] = useState(0);
  const [active, setActive] = useState(0);
  const [closedAt, setClosedAt] = useState<number | null>(null);

  // The caret can move without the text changing (arrow keys, a click).
  useEffect(() => {
    if (!members.length) return;
    const on = () => document.activeElement === areaRef.current && setCaretTick((n) => n + 1);
    document.addEventListener("selectionchange", on);
    return () => document.removeEventListener("selectionchange", on);
  }, [members.length, areaRef]);

  const found = useMemo(() => {
    const el = areaRef.current;
    if (!members.length || !el) return null;
    return findMention(value, el.selectionStart ?? value.length);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- caretTick stands for the caret position
  }, [value, caretTick, members.length, areaRef]);

  const matches = useMemo(() => (found ? filterMembers(members, found.query) : []), [found, members]);
  const open = !!found && matches.length > 0 && closedAt !== found.start;
  useEffect(() => setActive(0), [found?.query, found?.start]);
  useEffect(() => {
    if (!found) setClosedAt(null);
  }, [found]);

  const pick = (m: CrewMember) => {
    const el = areaRef.current;
    if (!found || !el) return;
    const caret = el.selectionStart ?? value.length;
    const insert = `@${mentionName(m, members)} `;
    const next = value.slice(0, found.start) + insert + value.slice(caret);
    setValue(next);
    const pos = found.start + insert.length;
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(pos, pos);
    });
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (!open || composing || e.nativeEvent.isComposing || e.keyCode === 229) return false;
    if (e.key === "ArrowDown") setActive((i) => (i + 1) % matches.length);
    else if (e.key === "ArrowUp") setActive((i) => (i - 1 + matches.length) % matches.length);
    else if (e.key === "Enter" || e.key === "Tab") pick(matches[Math.min(active, matches.length - 1)]);
    else if (e.key === "Escape") setClosedAt(found!.start);
    else return false;
    e.preventDefault();
    return true;
  };

  const menu = open ? <MentionMenu members={matches} activeIndex={active} onActive={setActive} onPick={pick} anchor={areaRef} /> : null;
  return { menu, open, onKeyDown };
}

function MentionMenu({
  members,
  activeIndex,
  onActive,
  onPick,
  anchor,
}: {
  members: CrewMember[];
  activeIndex: number;
  onActive: (i: number) => void;
  onPick: (m: CrewMember) => void;
  anchor: RefObject<HTMLTextAreaElement>;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  // Never taller than the room above the message box, so it stays on screen in a short window.
  const room = useMemo(() => menuPlacement(anchor.current).maxHeight, [anchor, members.length]);
  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(`[data-mention-index="${activeIndex}"]`)?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);
  return (
    <div
      className="absolute bottom-full left-0 z-40 mx-3 mb-2 w-[min(280px,calc(100%-1.5rem))] origin-bottom-left animate-menu-in overflow-hidden rounded-xl border border-line bg-paper-raised shadow-pop"
      onMouseDown={(e) => e.preventDefault()} // keep the cursor in the message box
    >
      <div ref={listRef} role="listbox" aria-label="Members" className="overflow-y-auto p-1" style={{ maxHeight: Math.min(240, Math.max(80, room)) }}>
        {members.map((m, i) => (
          <button
            key={m.id}
            type="button"
            role="option"
            aria-selected={i === activeIndex}
            data-mention-index={i}
            onMouseEnter={() => onActive(i)}
            onClick={() => onPick(m)}
            className={cn("press flex w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left transition-colors duration-[140ms] ease-out", i === activeIndex ? "bg-ink/5" : "hover:bg-state-hover")}
          >
            <CrewAvatar member={m} size={24} />
            <span className="min-w-0 flex-1 truncate text-[13px] font-medium text-ink">{m.name}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

/** The group's members from the store, for the composer. Empty outside a group chat. */
export function useGroupMembers(): CrewMember[] {
  const crew = useApp((s) => s.crew);
  const ids = useApp((s) => (s.activeChatId ? s.chats[s.activeChatId]?.crewIds : undefined));
  const messages = useApp((s) => (s.activeChatId ? s.chats[s.activeChatId]?.messages : undefined));
  // In a shared chat, the people and crew from other computers can be @named too.
  const others = useMemo(() => roomMembers(messages ?? []), [messages]);
  const othersKey = others.map((m) => m.id).join("\n");
  return useMemo(
    () => [...(ids ?? []).flatMap((id) => crew.find((m) => m.id === id) ?? []), ...others],
    [crew, ids, othersKey], // eslint-disable-line react-hooks/exhaustive-deps
  );
}
