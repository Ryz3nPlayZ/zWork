import { useState } from "react";
import { ArrowRight, Check, Copy } from "lucide-react";
import { Link } from "../lib/router";
import { PageHeader } from "./PageHeader";
import { Section } from "../sections/ui";

/**
 * Where a group-chat invite link lands (tryzwork.app/join/<code>#k=<key>).
 * The key after # never reaches a server; this page only hands the whole
 * link back to copy into the app.
 */
export function JoinPage() {
  const [copied, setCopied] = useState(false);
  const link = window.location.href;
  const hasKey = window.location.hash.includes("k=");

  const copy = () => {
    navigator.clipboard?.writeText(link).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1800);
      },
      () => {},
    );
  };

  return (
    <>
      <PageHeader eyebrow="Invite" title={<>You're invited to a <em className="text-ink-soft">group chat.</em></>}>
        {hasKey
          ? "Group chats happen inside the zWork app. Copy this link, then paste it in zWork."
          : "This link is missing its last part, the bit after #. Ask the person who invited you to send the whole link again."}
      </PageHeader>
      {hasKey && (
        <Section className="pb-40">
          <ol className="max-w-[58ch] list-decimal space-y-3 pl-5 text-[17px] leading-relaxed text-ink-muted">
            <li>Copy the invite link.</li>
            <li>
              Open zWork. Don't have it yet?{" "}
              <Link href="/download" className="text-ink underline underline-offset-4">
                Download zWork
              </Link>
              .
            </li>
            <li>Go to Crew, choose Join a group chat, and paste the link.</li>
          </ol>
          <div className="mt-10 flex flex-wrap gap-3">
            <button
              type="button"
              onClick={copy}
              className="press inline-flex h-12 items-center gap-2 rounded-full bg-ink px-6 text-[15px] font-medium text-paper hover:bg-ink/90"
            >
              {copied ? <Check className="h-4 w-4" /> : <Copy className="h-4 w-4" />}
              {copied ? "Copied" : "Copy invite link"}
            </button>
            <Link
              href="/download"
              className="press inline-flex h-12 items-center gap-2 rounded-full border border-line px-6 text-[15px] font-medium text-ink hover:bg-ink/5"
            >
              Download zWork
              <ArrowRight className="h-4 w-4" />
            </Link>
          </div>
          <p className="mt-6 max-w-[58ch] text-[14px] text-ink-muted">
            Messages are end-to-end encrypted. Anyone with this link can join for the next 7 days, so don't post it publicly.
          </p>
        </Section>
      )}
    </>
  );
}
