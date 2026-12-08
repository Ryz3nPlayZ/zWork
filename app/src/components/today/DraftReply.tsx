import { useEffect, useState } from "react";
import { Check, PenLine } from "lucide-react";
import { api } from "../../lib/api";
import { useApp } from "../../lib/store";
import { Button } from "../page/Page";

/**
 * A drafted reply the user reads, edits and approves. The draft lives in the
 * inbox as an approval; "Approve and send" runs it through the same path as
 * the Inbox page. Nothing goes out without this click.
 */
export function DraftReply({
  threadId,
  draft,
  to,
  canSend,
  onChanged,
}: {
  threadId: string;
  draft: { item_id: string; body: string } | null;
  to: string;
  canSend: boolean;
  onChanged: () => void;
}) {
  const fetchInbox = useApp((s) => s.fetchInbox);
  const setView = useApp((s) => s.setView);
  const [text, setText] = useState(draft?.body ?? "");
  const [busy, setBusy] = useState<"draft" | "send" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState(false);

  useEffect(() => setText(draft?.body ?? ""), [draft?.item_id, draft?.body]);

  async function makeDraft() {
    setBusy("draft");
    setError(null);
    try {
      const res = await api.todayDraft(threadId);
      if (!res.ok) setError(res.error ?? "Couldn't draft a reply.");
      onChanged();
      void fetchInbox();
    } catch {
      setError("Couldn't draft a reply.");
    } finally {
      setBusy(null);
    }
  }

  async function send() {
    if (!draft) return;
    setBusy("send");
    setError(null);
    try {
      if (text.trim() !== draft.body.trim()) {
        const saved = await api.todayEditDraft(draft.item_id, text);
        if (!saved.ok) {
          setError(saved.error ?? "Couldn't save your edits.");
          return;
        }
      }
      const res = await api.approveInboxItem(draft.item_id);
      if (!res.ok) {
        setError(res.error ?? "That didn't go through. Try again.");
        return;
      }
      setSent(true);
      void fetchInbox();
      onChanged();
    } catch {
      setError("That didn't go through. Try again.");
    } finally {
      setBusy(null);
    }
  }

  if (sent) {
    return (
      <p className="flex items-center gap-1.5 text-[12.5px] text-success">
        <Check className="h-3.5 w-3.5" /> Sent to {to}
      </p>
    );
  }

  if (!draft) {
    return (
      <div className="flex flex-wrap items-center gap-2">
        <Button icon={<PenLine />} disabled={busy !== null} onClick={() => void makeDraft()}>
          {busy === "draft" ? "Drafting…" : "Draft a reply"}
        </Button>
        {error && <span className="text-[12px] text-error">{error}</span>}
      </div>
    );
  }

  const edited = text.trim() !== draft.body.trim();
  return (
    <div className="space-y-2">
      <textarea
        value={text}
        onChange={(e) => setText(e.target.value)}
        rows={Math.min(10, Math.max(4, text.split("\n").length + 1))}
        aria-label={`Reply to ${to}`}
        className="ring-focus w-full resize-y rounded-lg border border-line bg-paper px-3 py-2 text-[13px] leading-relaxed text-ink focus:border-line-strong focus:outline-none"
      />
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="primary"
          icon={<Check />}
          disabled={busy !== null || !canSend || !text.trim()}
          onClick={() => void send()}
          title={canSend ? `Send this reply to ${to}` : "Connect Gmail in Connectors to send"}
        >
          {busy === "send" ? "Sending…" : edited ? "Save and send" : "Approve and send"}
        </Button>
        <span className="text-[12px] text-ink-faint">
          {canSend ? (
            <>Goes to {to} only when you press send. It also waits in your Inbox.</>
          ) : (
            <>
              Sending uses your Gmail app connection.{" "}
              <button type="button" className="underline hover:text-ink" onClick={() => setView("connectors")}>
                Connect Gmail
              </button>{" "}
              to send.
            </>
          )}
        </span>
      </div>
      {error && <p className="text-[12px] text-error">{error}</p>}
    </div>
  );
}
