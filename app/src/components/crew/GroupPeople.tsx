import { useEffect, useRef, useState } from "react";
import { Check, Copy, UserMinus, UserPlus } from "lucide-react";
import { useApp } from "../../lib/store";
import { Button, useConfirm } from "../page/Page";
import { CrewAvatar } from "./CrewAvatar";
import { roomMember } from "./groupChat";

/**
 * The people in a group chat, in the group panel: who's in it, an invite link to copy, and (for
 * whoever started the group) Remove. Sharing starts the first time someone asks for a link;
 * `startInvite` makes one as soon as the panel opens (the header's Invite button).
 */
export function GroupPeople({ chatId, startInvite = false }: { chatId: string; startInvite?: boolean }) {
  const link = useApp((s) => s.rooms[chatId]);
  const shareChat = useApp((s) => s.shareChat);
  const removePerson = useApp((s) => s.removePerson);
  const loadRooms = useApp((s) => s.loadRooms);
  const [invite, setInvite] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [confirmDialog, askConfirm] = useConfirm();
  const linkRef = useRef<HTMLInputElement>(null);
  // Who's in the group can change while you're away; look again when the panel opens.
  useEffect(() => void loadRooms(), [loadRooms]);

  const makeLink = async () => {
    setBusy(true);
    setError(null);
    const res = await shareChat(chatId);
    setBusy(false);
    if (res.link) setInvite(res.link);
    else setError(res.error ?? "zWork couldn't make a link. Try again.");
  };
  const asked = useRef(false);
  useEffect(() => {
    if (!startInvite || asked.current) return;
    asked.current = true;
    void makeLink();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [startInvite]);
  useEffect(() => {
    if (invite && startInvite) linkRef.current?.focus();
  }, [invite, startInvite]);
  // Leaving drops the link you made, so a fresh one is asked for next time.
  useEffect(() => {
    if (!link) setInvite(null);
  }, [link]);

  const copy = () => {
    if (!invite) return;
    navigator.clipboard.writeText(invite).catch(() => {});
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1600);
  };
  const remove = async (userId: string, name: string) => {
    const ok = await askConfirm({
      title: `Remove ${name} from the group?`,
      body: `${name} stops getting new messages here. The group's key doesn't change yet, so if ${name} kept an invite link that hasn't expired, they could join again and read new messages.`,
      confirmLabel: "Remove",
    });
    if (!ok) return;
    setBusy(true);
    setError(await removePerson(chatId, userId, name));
    setBusy(false);
  };

  const people = link?.room?.members ?? [];
  const iStarted = people.some((p) => p.user_id === link?.me && p.is_owner);

  return (
    <section aria-labelledby="group-people-heading" data-testid="group-people">
      <h3 id="group-people-heading" className="mb-1.5 text-[12px] font-semibold text-ink-soft">
        People
      </h3>
      {people.length > 0 && (
        <ul className="mb-2 space-y-1.5" aria-label="People in this group">
          {people.map((p) => {
            const me = p.user_id === link?.me;
            return (
              <li key={p.user_id} className="flex items-center gap-3 rounded-xl border border-line bg-paper-raised p-2">
                <CrewAvatar member={roomMember(`room:${p.name}`)} size={32} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13.5px] font-medium text-ink" title={p.name}>
                    {me ? `${p.name} (you)` : p.name}
                  </span>
                  {p.is_owner && <span className="block text-[12px] text-ink-muted">Started the group</span>}
                </span>
                {iStarted && !me && (
                  <Button disabled={busy} onClick={() => void remove(p.user_id, p.name)} aria-label={`Remove ${p.name}`}>
                    <UserMinus className="h-3.5 w-3.5" aria-hidden /> Remove
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {invite ? (
        <div className="space-y-2">
          <div className="flex items-center gap-2">
            <input
              ref={linkRef}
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
            Anyone with this link can join for 7 days. They'll see messages sent from now on, not the ones before.
          </p>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Button icon={<UserPlus />} disabled={busy} onClick={() => void makeLink()}>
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
      {confirmDialog}
    </section>
  );
}
