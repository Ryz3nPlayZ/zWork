import { BotAvatar, botAvatarTypes, type BotAvatarShading, type BotAvatarState, type BotAvatarType } from "bot-avatars";
import type { CrewMember } from "../../lib/api";
import { useApp } from "../../lib/store";
import { useResolvedTheme } from "../../lib/theme";
import { cn } from "../../lib/cn";
import { initials } from "./groupChat";

/** Working while one of their chats is running; sleeping while they wait on a schedule. */
function useCrewState(id: string): BotAvatarState {
  const working = useApp((s) =>
    Object.values(s.chats).some((c) => c.crewId === id && c.working) ||
    s.scheduledTasks.some((t) => t.crew_id === id && t.running));
  const scheduled = useApp((s) => s.scheduledTasks.some((t) => t.crew_id === id && t.enabled));
  return working ? "working" : scheduled ? "sleeping" : "default";
}

export function CrewAvatar({
  member,
  size = 32,
  shading = "smooth",
  className,
  working,
}: {
  member: CrewMember;
  size?: number | string;
  /** "smooth" in lists, "fabric" on the member's own page. */
  shading?: BotAvatarShading;
  className?: string;
  /** Overrides the avatar's own idea of "working" (a group chat knows who is replying). */
  working?: boolean;
}) {
  // A person in a shared chat (see roomMember): their initials, not a bot.
  if ((member as { person?: boolean }).person) {
    const px = typeof size === "number" ? `${size}px` : size;
    return (
      <span
        role="img"
        aria-label={member.name}
        data-testid="person-avatar"
        className={cn("flex shrink-0 select-none items-center justify-center rounded-full font-semibold text-ink", className)}
        style={{ width: px, height: px, fontSize: `calc(${px} * 0.4)`, backgroundColor: `color-mix(in srgb, ${member.color} 24%, rgb(var(--paper-raised)))` }}
      >
        {initials(member.name)}
      </span>
    );
  }
  return <BotFace member={member} size={size} shading={shading} className={className} working={working} />;
}

function BotFace({ member, size, shading, className, working }: { member: CrewMember; size: number | string; shading: BotAvatarShading; className?: string; working?: boolean }) {
  const own = useCrewState(member.id);
  const state: BotAvatarState = working === undefined ? own : working ? "working" : own === "working" ? "default" : own;
  const theme = useResolvedTheme();
  const type = botAvatarTypes.includes(member.avatar as BotAvatarType)
    ? (member.avatar as BotAvatarType)
    : "clover";
  const label = state === "working" ? "working" : state === "sleeping" ? "waiting on a schedule" : "";

  return (
    <BotAvatar
      type={type}
      state={state}
      color={member.color || "#d97757"}
      size={size}
      interactive={false}
      shading={shading}
      theme={theme}
      role="img"
      aria-label={label ? `${member.name}, ${label}` : member.name}
      className={cn("shrink-0", className)}
    />
  );
}
