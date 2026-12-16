import { useState } from "react";
import { Check, UserPlus } from "lucide-react";
import { useApp } from "../../lib/store";
import type { CrewMember } from "../../lib/api";
import { cn } from "../../lib/cn";
import { Button, Dialog } from "../page/Page";
import { CrewAvatar } from "./CrewAvatar";

/** Up to this many members, so a group chat stays a conversation. Matches the backend's limit. */
export const GROUP_MAX = 4;

/** Pick up to 4 crew members, and whether to invite people, then start the group chat. */
export function GroupChatDialog({ crew, onClose }: { crew: CrewMember[]; onClose: () => void }) {
  const startGroupChat = useApp((s) => s.startGroupChat);
  const openGroupSheet = useApp((s) => s.openGroupSheet);
  const [picked, setPicked] = useState<string[]>([]);
  const [invite, setInvite] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const toggle = (id: string) =>
    setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : p.length < GROUP_MAX ? [...p, id] : p));

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      await startGroupChat(picked);
      onClose();
      // The group panel opens with a link ready to send.
      const chatId = useApp.getState().activeChatId;
      if (invite && chatId) openGroupSheet({ chatId, invite: true });
    } catch {
      setError("Couldn't start the group chat. Check that zWork is running, then try again.");
      setBusy(false);
    }
  };

  return (
    <Dialog
      title="New group chat"
      onClose={onClose}
      footer={
        <>
          <span className="mr-auto text-[12px] tabular-nums text-ink-soft" aria-live="polite">
            {picked.length} of {GROUP_MAX} chosen
          </span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={(picked.length === 0 && !invite) || busy} onClick={() => void start()}>
            Start chat
          </Button>
        </>
      }
    >
      <p className="text-[12.5px] leading-relaxed text-ink-soft">
        {`Choose up to ${GROUP_MAX} crew. Each message is answered by the one you @name, or whoever fits best. You can invite people, add crew or take them out later.`}
      </p>
      <label
        className={cn(
          "relative flex cursor-pointer items-center gap-3 rounded-xl border p-2 transition-[background-color,border-color] duration-[140ms] ease-out ring-focus-within",
          invite ? "border-ink bg-paper" : "border-line bg-paper-raised hover:bg-paper",
        )}
      >
        <input type="checkbox" className="sr-only" checked={invite} onChange={() => setInvite((v) => !v)} aria-label="Invite people" />
        <span aria-hidden="true" className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full border border-line-strong bg-paper-sunken text-ink-soft">
          <UserPlus className="h-4 w-4" />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13.5px] font-medium text-ink">Invite people</span>
          <span className="block truncate text-[12px] text-ink-soft">Get a link for other zWork users once the chat starts</span>
        </span>
        <span
          aria-hidden="true"
          className={cn("flex h-5 w-5 shrink-0 items-center justify-center rounded-md border", invite ? "border-ink bg-ink text-paper" : "border-line-strong")}
        >
          {invite && <Check className="h-3.5 w-3.5" strokeWidth={3} />}
        </span>
      </label>
      <ul className="space-y-1.5">
        {crew.map((member) => {
          const on = picked.includes(member.id);
          const full = !on && picked.length >= GROUP_MAX;
          return (
            <li key={member.id}>
              <label
                className={cn(
                  "relative flex cursor-pointer items-center gap-3 rounded-xl border p-2 transition-[background-color,border-color] duration-[140ms] ease-out ring-focus-within",
                  on ? "border-ink bg-paper" : "border-line bg-paper-raised hover:bg-paper",
                  full && "cursor-not-allowed opacity-40 hover:bg-paper-raised",
                )}
              >
                <input
                  type="checkbox"
                  className="sr-only"
                  checked={on}
                  disabled={full}
                  onChange={() => toggle(member.id)}
                  aria-label={member.name}
                />
                <CrewAvatar member={member} size={36} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13.5px] font-medium text-ink">{member.name}</span>
                  <span className="block truncate text-[12px] text-ink-soft">{member.instructions}</span>
                </span>
                <span
                  aria-hidden="true"
                  className={cn(
                    "flex h-5 w-5 shrink-0 items-center justify-center rounded-md border",
                    on ? "border-ink bg-ink text-paper" : "border-line-strong",
                  )}
                >
                  {on && <Check className="h-3.5 w-3.5" strokeWidth={3} />}
                </span>
              </label>
            </li>
          );
        })}
      </ul>
      {error && <p role="alert" className="text-[12.5px] text-error">{error}</p>}
    </Dialog>
  );
}
