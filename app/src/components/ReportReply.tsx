import { useState } from "react";
import { createPortal } from "react-dom";
import { ThumbsDown } from "lucide-react";
import { api } from "../lib/api";
import { cn } from "../lib/cn";
import type { Message } from "../lib/store";
import { IconButton } from "./IconButton";
import { Button, Dialog, Field, Segmented, inputClass } from "./page/Page";

type Reason = "harmful" | "wrong" | "other";

/** The thumbs-down under a reply: marks it, and opens a short form that tells the zWork team. */
export function ReportReply({ message, onBadResponse }: { message: Message; onBadResponse?: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  const bad = message.feedback === "bad";
  return (
    <>
      <IconButton
        icon={<ThumbsDown className={cn(bad && "text-error fill-error/20")} />}
        label="Report this reply"
        size="sm"
        active={bad}
        onClick={() => {
          onBadResponse?.(message.id);
          setOpen(true);
        }}
      />
      {/* On the page itself: a bubble that moves would carry a fixed layer with it. */}
      {open && createPortal(<ReportDialog message={message} onClose={() => setOpen(false)} />, document.body)}
    </>
  );
}

function ReportDialog({ message, onClose }: { message: Message; onClose: () => void }) {
  const [reason, setReason] = useState<Reason>("harmful");
  const [note, setNote] = useState("");
  const [sending, setSending] = useState(false);
  const [code, setCode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const send = async () => {
    setSending(true);
    setError(null);
    try {
      setCode(await api.reportReply({ reason, note: note.trim(), reply: message.content, model: message.resolvedModel ?? "" }));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't send the report. Try again.");
    } finally {
      setSending(false);
    }
  };

  if (code) {
    return (
      <Dialog title="Report sent" onClose={onClose} footer={<Button key="done" variant="primary" autoFocus onClick={onClose}>Done</Button>}>
        <p className="text-[13px] leading-relaxed text-ink" role="status">
          Thanks. The zWork team can now read this reply. Your code is{" "}
          <span className="select-text whitespace-nowrap font-mono text-[12.5px] font-semibold">{code}</span>, in case you want to ask about it.
        </p>
      </Dialog>
    );
  }
  return (
    <Dialog
      title="Report this reply"
      description="Sends this reply and your note to the zWork team. Your question and the rest of the chat stay here."
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={send} disabled={sending}>{sending ? "Sending" : "Send report"}</Button>
        </>
      }
    >
      <Field label="What's wrong with it?">
        <Segmented
          label="What's wrong with it?"
          value={reason}
          onChange={setReason}
          options={[
            { value: "harmful", label: "Harmful" },
            { value: "wrong", label: "Wrong" },
            { value: "other", label: "Something else" },
          ]}
        />
      </Field>
      <Field label="Note" htmlFor="report-note" optional>
        <textarea
          id="report-note"
          rows={3}
          maxLength={4000}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          className={cn(inputClass, "resize-none")}
          placeholder="What should we know?"
        />
      </Field>
      {error && <p role="alert" className="text-[12.5px] text-error">{error}</p>}
    </Dialog>
  );
}
