import { useEffect, useState } from "react";
import { Check, Copy, Link2, LogOut } from "lucide-react";
import { useApp } from "../../lib/store";
import { Button, useConfirm } from "../page/Page";
import { CrewAvatar } from "./CrewAvatar";
import { roomMember } from "./groupChat";

/**
 * The people in a group chat, in the members sheet: who's in it (once shared), an invite link to
 * copy, and Leave. Sharing starts the first time someone asks for a link.
 */
export function GroupPeople({ chatId }: { chatId: string }) {
  const link = useApp((s) => s.rooms[chatId]);
  const shareChat = useApp((s) => s.shareChat);
  const leaveRoom = useApp((s) => s.leaveRoom);
  const [invite, setInvite] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [confirmDialog, askConfirm] = useConfirm();
  const loadRooms = useApp((s) => s.loadRooms);
  // Who's in the group can change while you're away; look again when the sheet opens.
  useEffect(() => void loadRooms(), [loadRooms]);

  const makeLink = async () => {
    setBusy(true);
    setError(null);
    const res = await shareChat(chatId);
    setBusy(false);
    if (res.link) setInvite(res.link);
    else setError(res.error ?? "zWork couldn't do that. Try again.");
  };
  const copy = () => {
    if (!invite) return;
    navigator.clipboard.writeText(invite).catch(() => {});
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1600);
  };
  const leave = async () => {
    const ok = await askConfirm({
      title: "Leave this group?",
      body: "You'll stop getting new messages. What's already here stays on this computer.",
      confirmLabel: "Leave group",
    });
    if (!ok) return;
    setError(await leaveRoom(chatId));
    setInvite(null);
  };

  const people = link?.room?.members ?? [];

  return (
    <section aria-labelledby="group-people-heading" data-testid="group-people">
      <h3 id="group-people-heading" className="mb-1.5 text-[12px] font-semibold text-ink-soft">
        People
      </h3>
      {people.length > 0 && (
        <ul className="mb-2 space-y-1.5" aria-label="People in this group">
          {people.map((p) => (
            <li key={p.user_id} className="flex items-center gap-3 rounded-xl border border-line bg-paper-raised p-2">
              <CrewAvatar member={roomMember(`room:${p.name}`)} size={32} />
              <span className="min-w-0 flex-1 truncate text-[13.5px] font-medium text-ink">
                {p.user_id === link?.me ? `${p.name} (you)` : p.name}
              </span>
              {p.is_owner && <span className="shrink-0 text-[12px] text-ink-muted">Started the group</span>}
            </li>
          ))}
        </ul>
      )}
      {invite ? (
        <div className="space-y-2">
          <div className="flex items-center gap-2">
            <input
              readOnly
              value={invite}
              aria-label="Invite link"
              onFocus={(e) => e.currentTarget.select()}
              className="min-w-0 flex-1 rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[13px] text-ink ring-focus"
            />
            <Button variant="primary" icon={copied ? <Check /> : <Copy />} onClick={copy}>
              {copied ? "Copied" : "Copy link"}
            </Button>
          </div>
          <p className="text-[12px] leading-relaxed text-ink-soft">
            Anyone with this link can join for 7 days. They'll see messages sent after you shared this chat, not the ones before.
          </p>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Button icon={<Link2 />} disabled={busy} onClick={() => void makeLink()}>
            {busy ? "Making a link…" : "Invite people"}
          </Button>
          {!link && <p className="min-w-[180px] flex-1 text-[12px] leading-relaxed text-ink-soft">Send a link to other zWork users so they can chat here too.</p>}
        </div>
      )}
      {link && (
        <p className="mt-2 text-[12px] leading-relaxed text-ink-soft">
          Messages are end-to-end encrypted, so zWork can't read them. Anyone with the invite link can, so send it only to people you trust.
        </p>
      )}
      {error && (
        <p role="alert" data-testid="group-people-error" className="mt-2 text-[12.5px] text-ink">
          {error}
        </p>
      )}
      {link && (
        <Button className="mt-3" icon={<LogOut />} onClick={() => void leave()}>
          Leave group
        </Button>
      )}
      {confirmDialog}
    </section>
  );
}
