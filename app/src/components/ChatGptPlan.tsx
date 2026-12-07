import { Loader2 } from "lucide-react";
import { useChatGptPlan } from "../lib/useChatGptPlan";
import { Badge, Button } from "./page/Page";

/** Settings → Models card. Renders nothing while the feature is switched off. */
export function ChatGptPlan() {
  const { status, busy, error, connect, disconnect, manageUsage } = useChatGptPlan();
  if (!status?.available) return null;
  const state = status.state ?? "signed_out";

  return (
    <section className="rounded-2xl border border-line bg-paper-raised p-4">
      <div className="flex items-center gap-2">
        <h3 className="text-[14px] font-semibold text-ink">Use your ChatGPT subscription</h3>
        {state === "connected" && <Badge tone="success">Connected</Badge>}
        {state === "signed_out" && <Badge>Signed out</Badge>}
        {state === "plan_off" && <Badge tone="warning">Permission needed</Badge>}
        {state === "signing_in" && (
          <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-muted" aria-label="Waiting for sign-in" />
        )}
      </div>

      <p className="mt-1 text-[13px] leading-5 text-ink-muted">
        {state === "connected" &&
          `${status.email ? `Signed in as ${status.email}. ` : ""}Pick a model marked “Your ChatGPT plan” under the message box. Those messages don't use your zWork allowance. Scheduled tasks use your other models.`}
        {state === "signed_out" &&
          "Run zWork on the ChatGPT plan you already pay for. Those messages don't use your zWork allowance."}
        {state === "signing_in" && "Finish signing in in your browser."}
        {state === "plan_off" && "You're signed in, but zWork isn't allowed to use your plan yet."}
      </p>
      {error && <p className="mt-2 text-[12px] text-error">{error}</p>}

      <div className="mt-3 flex flex-wrap gap-2">
        {state === "signed_out" && (
          <Button variant="primary" disabled={busy} onClick={connect}>
            Continue with ChatGPT
          </Button>
        )}
        {state === "signing_in" && (
          <>
            <Button disabled={busy} onClick={connect}>Open sign-in again</Button>
            <Button disabled={busy} onClick={disconnect}>Cancel</Button>
          </>
        )}
        {state === "plan_off" && (
          <Button variant="primary" disabled={busy} onClick={connect}>
            Allow plan use
          </Button>
        )}
        {state === "connected" && <Button onClick={manageUsage}>Manage usage</Button>}
        {(state === "connected" || state === "plan_off") && (
          <Button disabled={busy} onClick={disconnect}>Disconnect</Button>
        )}
      </div>

      <p className="mt-3 border-t border-line-soft pt-3 text-[12px] leading-5 text-ink-faint">
        Claude Pro and Max plans only work in Anthropic's own apps. To use Claude here, add a Claude API key with “Add model”.
      </p>
    </section>
  );
}
