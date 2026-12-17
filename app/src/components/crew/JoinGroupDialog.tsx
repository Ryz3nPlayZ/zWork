import { useState } from "react";
import { useApp } from "../../lib/store";
import { Button, Dialog } from "../page/Page";

/**
 * Paste an invite link from another zWork user to join their group chat.
 * `initialLink` comes from an invite opened in zWork; it still waits for Join.
 */
export function JoinGroupDialog({ onClose, initialLink }: { onClose: () => void; initialLink?: string }) {
  const joinRoom = useApp((s) => s.joinRoom);
  const [link, setLink] = useState(initialLink ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const join = async () => {
    setBusy(true);
    setError(null);
    const why = await joinRoom(link);
    if (why) {
      setError(why);
      setBusy(false);
    } else onClose();
  };

  return (
    <Dialog
      title="Join a group chat"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!link.trim() || busy} onClick={() => void join()}>
            {busy ? "Joining…" : "Join"}
          </Button>
        </>
      }
    >
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (link.trim() && !busy) void join();
        }}
      >
        <label className="block text-[12.5px] leading-relaxed text-ink-soft" htmlFor="join-group-link">
          {initialLink ? "A link is asking you to join this group chat. Join only if you know who sent it." : "Paste the invite link someone sent you."}
        </label>
        <input
          id="join-group-link"
          autoFocus
          value={link}
          onChange={(e) => setLink(e.target.value)}
          placeholder="https://tryzwork.app/join/…"
          spellCheck={false}
          autoComplete="off"
          className="w-full rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[13px] text-ink placeholder:text-ink-muted ring-focus"
        />
        {error && (
          <p role="alert" data-testid="join-group-error" className="text-[12.5px] text-error">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}
