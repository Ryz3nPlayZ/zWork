import { useMemo } from "react";
import { useApp } from "../../lib/store";
import { CrewAvatar } from "./CrewAvatar";
import { ROOM_PREFIX, roomMember, roomMembers } from "./groupChat";

/**
 * The group's members as a stack of avatars at the top of the thread. Whoever is replying shows
 * the avatar's working state. It is one button: it opens the members sheet through `onOpen`.
 */
export function GroupHeaderStrip({ chatId, onOpen }: { chatId: string; onOpen: () => void }) {
  const crew = useApp((s) => s.crew);
  const ids = useApp((s) => s.chats[chatId]?.crewIds);
  const replying = useApp((s) => s.chats[chatId]?.replying);
  const working = useApp((s) => !!s.chats[chatId]?.working);
  const lastSpeaker = useApp((s) => [...(s.chats[chatId]?.messages ?? [])].reverse().find((m) => m.role === "assistant")?.speaker);
  const room = useApp((s) => s.rooms[chatId]);
  const crewHere = useMemo(() => (ids ?? []).flatMap((id) => crew.find((m) => m.id === id) ?? []), [crew, ids]);
  // In a shared chat, the other people first, then the crew.
  // Until the member list has loaded, whoever has written stands in for it; after that the list
  // wins, so someone who left drops out even though their messages stay.
  const speakers = useApp((s) => (s.rooms[chatId] ? roomMembers(s.chats[chatId]?.messages ?? []).filter((m) => m.person).map((m) => m.id).join("\n") : ""));
  const members = useMemo(() => {
    const people = new Map(
      (room?.room?.members ?? []).filter((p) => p.user_id !== room?.me).map((p) => [ROOM_PREFIX + p.name, roomMember(ROOM_PREFIX + p.name)]),
    );
    if (!room?.room) for (const id of speakers ? speakers.split("\n") : []) if (!people.has(id)) people.set(id, roomMember(id));
    return [...people.values(), ...crewHere];
  }, [room, speakers, crewHere]);
  const active = new Set(replying ?? (working && lastSpeaker ? [lastSpeaker] : []));
  return (
    <button
      type="button"
      data-no-drag
      onClick={onOpen}
      aria-label={`Group members: ${members.map((m) => m.name).join(", ") || "none left"}`}
      title="Members"
      className="press ring-focus flex shrink-0 -space-x-2 rounded-full p-0.5 transition-colors duration-[140ms] ease-out hover:bg-state-hover"
    >
      {/* Four faces are enough to recognise the group; the full list is one click away, with no count badge. */}
      {members.slice(0, 4).map((m) => (
        <span key={m.id} className="rounded-full ring-2 ring-paper">
          <CrewAvatar member={m} size={26} working={active.has(m.id)} />
        </span>
      ))}
    </button>
  );
}
