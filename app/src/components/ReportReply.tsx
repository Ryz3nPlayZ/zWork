import { useState } from "react";
import { ThumbsDown } from "lucide-react";
import { api } from "../lib/api";
import { cn } from "../lib/cn";
import type { Message } from "../lib/store";
import { IconButton } from "./IconButton";
import { Field, Segmented } from "./page/Page";
import { ReportDialog } from "./ReportDialog";

type Reason = "harmful" | "wrong" | "other";

/** The thumbs-down under a reply: marks it, and opens a short form that tells the zWork team. */
export function ReportReply({ message, onBadResponse }: { message: Message; onBadResponse?: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  const [reason, setReason] = useState<Reason>("harmful");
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
      {open && (
        <ReportDialog
          title="Report this reply"
          description="Sends this reply and your note to the zWork team. Your question and the rest of the chat stay here."
          noteLabel="Note"
          optional
          placeholder="What should we know?"
          send={(note) => api.reportReply({ reason, note, reply: message.content, model: message.resolvedModel ?? "" })}
          onClose={() => setOpen(false)}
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
        </ReportDialog>
      )}
    </>
  );
}
