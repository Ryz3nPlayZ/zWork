import { useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button, Dialog, Field, inputClass } from "./page/Page";
import { cn } from "../lib/cn";

/** A short form that tells the zWork team something, then shows the report's code. */
export function ReportDialog({
  title,
  description,
  noteLabel,
  placeholder,
  optional = false,
  askEmail = false,
  send,
  children,
  onClose,
}: {
  title: string;
  description: string;
  noteLabel: string;
  placeholder: string;
  /** The report also says something without a note. */
  optional?: boolean;
  /** Someone who isn't signed in can leave an address for an answer. */
  askEmail?: boolean;
  /** Resolves to the report's code. */
  send: (note: string, email: string) => Promise<string>;
  /** Fields above the note. */
  children?: ReactNode;
  onClose: () => void;
}) {
  const [note, setNote] = useState("");
  const [email, setEmail] = useState("");
  const [sending, setSending] = useState(false);
  const [code, setCode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const submit = async () => {
    setSending(true);
    setError(null);
    try {
      setCode(await send(note.trim(), email.trim()));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't send the report. Try again.");
    } finally {
      setSending(false);
    }
  };

  // On the page itself: a chat bubble that moves would carry a fixed layer with it.
  return createPortal(
    code ? (
      <Dialog title="Report sent" onClose={onClose} footer={<Button key="done" variant="primary" autoFocus onClick={onClose}>Done</Button>}>
        <p className="text-[13px] leading-relaxed text-ink" role="status">
          Thanks. The zWork team can now read it. Your code is{" "}
          <span className="select-text whitespace-nowrap font-mono text-[12.5px] font-semibold">{code}</span>, in case you want to ask about it.
        </p>
      </Dialog>
    ) : (
      <Dialog
        title={title}
        description={description}
        onClose={onClose}
        footer={
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" onClick={submit} disabled={sending || (!optional && !note.trim())}>{sending ? "Sending" : "Send report"}</Button>
          </>
        }
      >
        {children}
        <Field label={noteLabel} htmlFor="report-note" optional={optional}>
          <textarea
            id="report-note"
            rows={3}
            autoFocus={!children}
            maxLength={4000}
            value={note}
            onChange={(e) => setNote(e.target.value)}
            className={cn(inputClass, "resize-none")}
            placeholder={placeholder}
          />
        </Field>
        {askEmail && (
          <Field label="Your email" htmlFor="report-email" optional hint="So the team can answer you.">
            <input id="report-email" type="email" autoComplete="email" maxLength={200} value={email} onChange={(e) => setEmail(e.target.value)} className={inputClass} />
          </Field>
        )}
        {error && <p role="alert" className="rounded-lg border border-error/30 bg-error/10 px-3 py-2 text-[12.5px] text-ink">{error}</p>}
      </Dialog>
    ),
    document.body,
  );
}
