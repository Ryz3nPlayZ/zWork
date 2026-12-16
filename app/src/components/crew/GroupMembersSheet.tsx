import { useState } from "react";
import { LogOut, UserMinus, UserPlus } from "lucide-react";
import { useApp } from "../../lib/store";
import { Button, Dialog, useConfirm } from "../page/Page";
import { CrewAvatar } from "./CrewAvatar";
import { GROUP_MAX } from "./GroupChatDialog";
import { GroupPeople } from "./GroupPeople";

/**
 * The group panel: everything about one group chat in one place. Its name, the people in it
 * (invite by link, remove), the crew (add up to 4, or take them out) and Leave.
 */
export function GroupMembersSheet({
  chatId,
  startInvite = false,
  onClose,
}: {
  chatId: string;
  startInvite?: boolean;
  onClose: () => void;
}) {
  const crew = useApp((s) => s.crew);
  const ids = useApp((s) => s.chats[chatId]?.crewIds ?? []);
  const title = useApp((s) => s.chats[chatId]?.title ?? "");
  const shared = useApp((s) => !!s.rooms[chatId]);
  const add = useApp((s) => s.addGroupMember);
  const remove = useApp((s) => s.removeGroupMember);
  const rename = useApp((s) => s.renameChat);
  const leaveRoom = useApp((s) => s.leaveRoom);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [name, setName] = useState(title);
  const [confirmDialog, askConfirm] = useConfirm();

  const run = async (action: () => Promise<string | null>) => {
    setBusy(true);
    setError(null);
    setError(await action());
    setBusy(false);
  };
  const saveName = () => {
    const next = name.trim();
    if (!next) return setName(title);
    if (next !== title) void rename(chatId, next);
  };
  const leave = async () => {
    const ok = await askConfirm({
      title: "Leave this group?",
      body: "You'll stop getting new messages. What's already here stays on this computer.",
      confirmLabel: "Leave group",
    });
    if (ok) await run(() => leaveRoom(chatId));
  };
  const inGroup = ids.map((id) => ({
    id,
    member: crew.find((m) => m.id === id),
  }));
  const others = crew.filter((m) => !ids.includes(m.id));

  return (
    <Dialog
      title="Group members"
      onClose={onClose}
      footer={
        <>
          <span
            className="mr-auto text-[12px] tabular-nums text-ink-soft"
            aria-live="polite"
          >
            {ids.length} of {GROUP_MAX} crew
          </span>
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          saveName();
        }}
      >
        <label htmlFor="group-name" className="mb-1.5 block text-[12px] font-semibold text-ink-soft">
          Group name
        </label>
        <div className="flex items-center gap-2">
          <input
            id="group-name"
            value={name}
            maxLength={200}
            onChange={(e) => setName(e.target.value)}
            className="min-w-0 flex-1 rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[13.5px] text-ink ring-focus"
          />
          {name.trim() && name.trim() !== title && (
            <Button type="submit" variant="primary">
              Save
            </Button>
          )}
        </div>
      </form>
      <GroupPeople chatId={chatId} startInvite={startInvite} />
      <section aria-label="Your crew">
        <h3 className="mb-1.5 text-[12px] font-semibold text-ink-soft">
          Your crew
        </h3>
        {inGroup.length === 0 && (
          <p className="mb-2 text-[12.5px] text-ink-soft">No crew in this group. Add one to have them answer here.</p>
        )}
        <ul className="space-y-1.5" aria-label="In this group">
          {inGroup.map(({ id, member }) => (
            <li
              key={id}
              className="flex items-center gap-3 rounded-xl border border-line bg-paper-raised p-2"
            >
              {member ? (
                <CrewAvatar member={member} size={32} />
              ) : (
                <span
                  aria-hidden="true"
                  className="h-8 w-8 shrink-0 rounded-full border border-line-strong bg-paper-sunken"
                />
              )}
              <span className="min-w-0 flex-1 truncate text-[13.5px] font-medium text-ink" title={member?.name}>
                {member ? member.name : "A former member"}
              </span>
              <Button
                disabled={busy}
                onClick={() => void run(() => remove(id))}
                aria-label={`Remove ${member ? member.name : "this member"}`}
              >
                <UserMinus className="h-3.5 w-3.5" aria-hidden /> Remove
              </Button>
            </li>
          ))}
        </ul>
        {others.length > 0 && (
          <ul className="mt-3 space-y-1.5" aria-label="Others in your crew">
            {others.map((member) => (
              <li
                key={member.id}
                className="flex items-center gap-3 rounded-xl border border-line p-2"
              >
                <CrewAvatar member={member} size={32} />
                <span className="min-w-0 flex-1 truncate text-[13.5px] text-ink" title={member.name}>
                  {member.name}
                </span>
                <Button
                  disabled={busy || ids.length >= GROUP_MAX}
                  onClick={() => void run(() => add(member.id))}
                  aria-label={`Add ${member.name}`}
                >
                  <UserPlus className="h-3.5 w-3.5" aria-hidden /> Add
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>
      {error && (
        <p role="alert" className="mt-2 text-[12.5px] text-ink">
          {error}
        </p>
      )}
      {shared && (
        <Button icon={<LogOut />} disabled={busy} onClick={() => void leave()}>
          Leave group
        </Button>
      )}
      {confirmDialog}
    </Dialog>
  );
}
