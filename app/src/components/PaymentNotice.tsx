import { useEffect, useState } from "react";
import { AlertTriangle, X } from "lucide-react";
import { type CloudUser, createBillingPortalSession, fetchCloudSession } from "../lib/cloud";
import { openExternal } from "../lib/openExternal";
import { IS_TAURI } from "../lib/platform";
import { Button } from "./page/Page";

const PLAN = { pro: "Pro", max: "Max" };

/** After a declined card Stripe tries again for a few weeks and then the plan
 *  ends. This says so while it can still be fixed. */
export function PaymentNotice({ user, onUserChanged }: { user: CloudUser | null; onUserChanged: (user: CloudUser) => void }) {
  const status = user?.subscription_status;
  const declined = status === "past_due" || status === "unpaid";
  const [hidden, setHidden] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  // Counts the visits to Stripe, so each one starts a fresh wait for the payment.
  const [visits, setVisits] = useState(0);

  useEffect(() => {
    if (!visits || !declined) return;
    const timer = setInterval(async () => {
      const now = await fetchCloudSession();
      if (now && now.subscription_status !== status) onUserChanged(now);
    }, 4000);
    const stop = setTimeout(() => clearInterval(timer), 10 * 60_000);
    return () => { clearInterval(timer); clearTimeout(stop); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visits, declined, status]);

  if (!user || !declined || hidden) return null;

  const updateCard = async () => {
    setBusy(true);
    setFailed(false);
    // Browsers block a tab that opens after a wait, so on the web it opens first.
    const tab = IS_TAURI ? null : window.open("", "_blank");
    if (tab) tab.opener = null;
    try {
      const { url } = await createBillingPortalSession();
      if (tab) tab.location.href = url;
      else await openExternal(url);
      setVisits((n) => n + 1);
    } catch {
      tab?.close();
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div role="status" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-b border-line bg-warning/10 px-4 py-2 text-[12.5px] text-ink">
      <p className="flex min-w-0 flex-1 basis-[260px] items-start gap-3">
        <AlertTriangle className="mt-px h-4 w-4 shrink-0 text-ink-soft" aria-hidden="true" />
        {failed
          ? "Your billing page didn't open. Check your connection and try again."
          : user.tier === "free"
            ? "Your last payment didn't go through, so you're on Free for now. Update your card to get your plan back."
            : `Your last payment didn't go through. Update your card to keep ${PLAN[user.tier]}.`}
      </p>
      <Button disabled={busy} onClick={() => void updateCard()}>Update card</Button>
      <button
        type="button"
        aria-label="Hide this until zWork opens again"
        onClick={() => setHidden(true)}
        className="press ring-focus grid h-8 w-8 shrink-0 place-items-center rounded-lg text-ink-muted hover:bg-state-hover hover:text-ink"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
