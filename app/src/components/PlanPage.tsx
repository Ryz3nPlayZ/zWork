import { useState, useRef, useEffect } from "react";
import { Check, ArrowUpRight } from "lucide-react";
import { DistortionWave } from "distortion-waves";
import { type CloudUser, createBillingCheckoutSession, createBillingPortalSession, isTeamCode, redeemAccessCode, pollForPlanChange } from "../lib/cloud";
import { cn } from "../lib/cn";
import { needsLightweightRendering } from "../lib/platform";
import type { BillingReturn } from "../lib/billingReturn";

const IS_TAURI = typeof window !== "undefined" && !!(window as any).__TAURI_INTERNALS__;

async function openUrl(url: string) {
  if (IS_TAURI) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("open_external", { url });
  } else {
    // Same tab: Stripe sends the browser back to the app when it's done, and a
    // new tab opened after an await is often blocked as a popup.
    window.location.assign(url);
  }
}

interface PricingTier {
  id: "free" | "pro" | "max";
  name: string;
  priceMonthly: number;
  priceAnnual: number;
  annualPerMonth: number;
  description: string;
  features: string[];
  cta: string;
  highlight?: boolean;
}

const TIERS: PricingTier[] = [
  {
    id: "free",
    name: "Free",
    priceMonthly: 0,
    priceAnnual: 0,
    annualPerMonth: 0,
    description: "Everything you need to try zWork on real work.",
    features: [
      "Up to 200 messages every 5 hours (shared)",
      "Up to 1,000 messages a week",
      "Runs on your computer",
      "One task at a time",
    ],
    cta: "Get started",
  },
  {
    id: "pro",
    name: "Pro",
    priceMonthly: 12,
    priceAnnual: 120,
    annualPerMonth: 10,
    description: "Higher limits and hosted access for serious work.",
    features: [
      "200 messages every 5 hours, just for you",
      "1,000 messages a week",
      "zWork's hosted AI models",
      "Up to 5 tasks at once",
      "Detailed usage stats",
      "Priority support",
    ],
    cta: "Upgrade to Pro",
    highlight: true,
  },
  {
    id: "max",
    name: "Max",
    priceMonthly: 50,
    priceAnnual: 500,
    annualPerMonth: 41.67,
    description: "Maximum capacity for power users and teams.",
    features: [
      "1,000 messages every 5 hours",
      "5,000 messages a week",
      "Up to 10 tasks at once",
      "Everything in Pro",
      "Faster replies when it's busy",
      "Dedicated support",
    ],
    cta: "Upgrade to Max",
  },
];

const RETURN_NOTICE: Record<BillingReturn, { tone: "success" | "muted"; text: string }> = {
  success: { tone: "success", text: "All done. Your plan updates here in a moment." },
  cancel: { tone: "muted", text: "Your plan stays as it is. Nothing was charged." },
  portal: { tone: "muted", text: "Your billing changes are saved." },
};

export function PlanPage({
  cloudUser,
  onUserChanged,
  billingReturn,
}: {
  cloudUser: CloudUser;
  onUserChanged?: (user: CloudUser | null) => void;
  billingReturn?: BillingReturn | null;
}) {
  const currentTier = cloudUser.tier as "free" | "pro" | "max";
  const [isAnnual, setIsAnnual] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [couponCode, setCouponCode] = useState("");
  const [couponBusy, setCouponBusy] = useState(false);
  const [couponDone, setCouponDone] = useState("");
  const [showCoupon, setShowCoupon] = useState(false);
  // The plan whose card has waved over to "Finish paying in your browser".
  const [checkoutTier, setCheckoutTier] = useState<string | null>(null);
  const stopPollRef = useRef<(() => void) | null>(null);

  const handleRedeem = async () => {
    const code = couponCode.trim();
    if (!code) return;
    setCouponBusy(true);
    setError("");
    try {
      const user = await redeemAccessCode(code);
      setCouponCode("");
      if (!isTeamCode(code)) {
        window.location.reload();
        return;
      }
      // Team codes don't change the plan: show the new models without a reload.
      onUserChanged?.(user);
      setShowCoupon(false);
      setCouponDone("Team models are now in your model menu.");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Invalid or expired code");
    } finally {
      setCouponBusy(false);
    }
  };

  const handleUpgrade = async (tierId: string) => {
    // Leaving a paid plan happens on the billing page too.
    if (tierId === "free") return handleManage();
    if (tierId !== "pro" && tierId !== "max") return;
    setBusy(true);
    setError("");
    setCheckoutTier(tierId);
    try {
      const session = await createBillingCheckoutSession(isAnnual, tierId);
      if (!session?.url) {
        setCheckoutTier(null);
        return;
      }
      await openUrl(session.url);
      stopPollRef.current?.();
      stopPollRef.current = pollForPlanChange(
        currentTier,
        (user) => {
          setCheckoutTier(null);
          onUserChanged?.(user);
        },
        undefined,
        // Checkout abandoned: fold the card back instead of waiting forever.
        () => setCheckoutTier(null),
      );
    } catch (err) {
      setCheckoutTier(null);
      setError(err instanceof Error ? err.message : "Failed to start checkout");
    } finally {
      setBusy(false);
    }
  };

  const cancelCheckout = () => {
    stopPollRef.current?.();
    stopPollRef.current = null;
    setCheckoutTier(null);
  };

  const handleManage = async () => {
    setBusy(true);
    setError("");
    try {
      const session = await createBillingPortalSession();
      if (session?.url) {
        await openUrl(session.url);
        // The portal isn't a payment; just pick up a plan change quietly.
        stopPollRef.current?.();
        stopPollRef.current = pollForPlanChange(currentTier, (user) => onUserChanged?.(user));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to open billing portal");
    } finally {
      setBusy(false);
    }
  };

  const isPaid = currentTier !== "free";

  // Back from Stripe on the web: the plan changes once Stripe's webhook lands,
  // which can trail the redirect by a few seconds.
  useEffect(() => {
    if (billingReturn !== "success" && billingReturn !== "portal") return;
    stopPollRef.current = pollForPlanChange(currentTier, (user) => onUserChanged?.(user), 60_000);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Clean up polling on unmount
  useEffect(() => {
    return () => { stopPollRef.current?.(); };
  }, []);

  return (
    <div className="flex h-full min-w-0 flex-1 overflow-y-auto bg-paper">
      <div className="mx-auto w-full max-w-[1060px] px-8 pt-8 pb-20">
        {/* Header */}
        <header className="mb-14 text-center">
          <h1 className="font-serif text-[42px] font-bold tracking-tight text-ink">Pricing</h1>
          <p className="mx-auto mt-4 max-w-[500px] text-[15px] leading-relaxed text-ink-soft">
            Upgrade for faster models, more tasks at once, and higher limits.
          </p>
        </header>

        {billingReturn && (
          <div
            className={cn(
              "mb-8 rounded-2xl border px-4 py-3 text-[13px]",
              RETURN_NOTICE[billingReturn].tone === "success"
                ? "border-success/20 bg-success/10 text-success"
                : "border-line bg-paper-raised text-ink-soft",
            )}
          >
            {RETURN_NOTICE[billingReturn].text}
          </div>
        )}

        {error && (
          <div className="mb-8 rounded-2xl border border-error/20 bg-error/10 px-4 py-3 text-[13px] text-error">
            {error}
          </div>
        )}

        {/* Monthly / Annual toggle */}
        <div className="mb-12 flex justify-center">
          <div className="inline-flex rounded-full border border-line bg-paper-raised p-1">
            <button
              type="button"
              onClick={() => setIsAnnual(false)}
              className={cn(
                "press rounded-full px-6 py-2.5 text-[13px] font-semibold transition-colors",
                !isAnnual ? "bg-ink text-paper" : "text-ink-muted hover:text-ink"
              )}
            >
              Monthly
            </button>
            <button
              type="button"
              onClick={() => setIsAnnual(true)}
              className={cn(
                "press rounded-full px-6 py-2.5 text-[13px] font-semibold transition-colors",
                isAnnual ? "bg-ink text-paper" : "text-ink-muted hover:text-ink"
              )}
            >
              Annual
              <span className={cn("ml-1.5 rounded-full px-1.5 py-0.5 text-[10px] font-bold", isAnnual ? "bg-paper/15 text-paper" : "bg-success/15 text-ink")}>
                Save 17%
              </span>
            </button>
          </div>
        </div>

        {/* Cards */}
        <div className="grid grid-cols-1 gap-5 md:grid-cols-3 items-start">
          {TIERS.map((tier) => (
            <PricingCard
              key={tier.id}
              tier={tier}
              isCurrent={currentTier === tier.id}
              isAnnual={isAnnual}
              busy={busy}
              checkingOut={checkoutTier === tier.id}
              onCancelCheckout={cancelCheckout}
              onUpgrade={() => handleUpgrade(tier.id)}
              onManage={handleManage}
              isPaid={isPaid}
            />
          ))}
        </div>

        {/* Coupon — small text link */}
        <div className="mt-10 text-center">
          {couponDone && !showCoupon && (
            <p role="status" className="mb-2 text-[12.5px] text-ink">{couponDone}</p>
          )}
          {!showCoupon ? (
            <button
              type="button"
              onClick={() => { setShowCoupon(true); setCouponDone(""); }}
              className="text-[12px] text-ink-muted hover:text-ink underline underline-offset-2 transition-colors"
            >
              Redeem access code
            </button>
          ) : (
            <div className="mx-auto inline-flex flex-col items-center gap-2">
              <div className="flex items-center gap-2">
                <label htmlFor="coupon-code-input" className="sr-only">
                  Access code
                </label>
                <input
                  id="coupon-code-input"
                  type="text"
                  value={couponCode}
                  onChange={(e) => setCouponCode(e.target.value)}
                  placeholder="Enter code…"
                  disabled={couponBusy}
                  className="block w-[200px] rounded-lg border border-line bg-paper px-3 py-1.5 text-[12px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none disabled:opacity-40"
                  onKeyDown={(e) => {
                    if (e.key === "Enter") handleRedeem();
                  }}
                />
                <button
                  type="button"
                  disabled={couponBusy || !couponCode.trim()}
                  onClick={handleRedeem}
                  className="press ring-focus rounded-lg bg-ink px-3 py-1.5 text-[12px] font-medium text-paper hover:bg-ink/90 disabled:opacity-40 disabled:cursor-not-allowed"
                >
                  {couponBusy ? "Redeeming…" : "Redeem"}
                </button>
                <button
                  type="button"
                  onClick={() => { setShowCoupon(false); setCouponCode(""); }}
                  className="text-[12px] text-ink-muted hover:text-ink"
                >
                  Cancel
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function PricingCard({
  tier,
  isCurrent,
  isAnnual,
  busy,
  checkingOut,
  onCancelCheckout,
  onUpgrade,
  onManage,
  isPaid,
}: {
  tier: PricingTier;
  isCurrent: boolean;
  isAnnual: boolean;
  busy: boolean;
  checkingOut: boolean;
  onCancelCheckout: () => void;
  onUpgrade: () => void;
  onManage: () => void;
  isPaid: boolean;
}) {
  const price = isAnnual ? tier.priceAnnual : tier.priceMonthly;
  const periodLabel = isAnnual ? "/year" : "/month";
  const isFree = tier.id === "free";
  const upgradeRef = useRef<HTMLButtonElement>(null);

  return (
    <div className="relative">
      {isCurrent && (
        <div className="absolute -top-3 left-1/2 z-10 -translate-x-1/2">
          <span className="inline-flex items-center rounded-full border border-line-strong bg-paper px-3 py-0.5 text-[11px] font-semibold text-ink shadow-sm">
            Current
          </span>
        </div>
      )}
    {/* The upgrade button sends a wave over its card while Stripe is open; closing or finishing checkout folds it back. */}
    <DistortionWave
      revealed={checkingOut}
      source={upgradeRef}
      reducedMotion={needsLightweightRendering() ? "always" : "system"}
      revealedContent={<CheckoutWaiting opening={busy} onCancel={onCancelCheckout} />}
      className={cn(
        "overflow-hidden rounded-2xl border transition-colors",
        isCurrent
          ? "border-ink/20 bg-paper-raised"
          : tier.highlight
            ? "border-ink/30 bg-paper-raised shadow-sm"
            : "border-line bg-paper-raised hover:border-line-strong"
      )}
    >
      <div className="flex flex-col p-7">
      {/* Plan name */}
      <div className="mb-5">
        <h3 className="text-[18px] font-bold tracking-tight text-ink">{tier.name}</h3>
        <p className="mt-1.5 text-[13px] text-ink-muted">{tier.description}</p>
      </div>

      {/* Price */}
      <div className="mb-6">
        <div className="flex items-baseline gap-1">
          <span className="text-[44px] font-bold tracking-tight text-ink">
            ${price}
          </span>
          <span className="text-[15px] text-ink-muted">{periodLabel}</span>
        </div>
        {/* Always render the billing line so cards align, even for Free */}
        <p className={cn("mt-1 text-[12px]", isFree ? "invisible" : "text-ink-muted")}>
          {isAnnual ? "Billed annually" : "Billed monthly"}
        </p>
      </div>

      {/* CTA */}
      {isCurrent && isPaid ? (
        <button
          type="button"
          onClick={onManage}
          disabled={busy}
          className="press ring-focus mb-6 w-full rounded-xl border border-line bg-paper px-4 py-3 text-[13px] font-semibold text-ink hover:bg-state-hover disabled:opacity-40"
        >
          Manage billing
        </button>
      ) : isCurrent ? (
        <button
          type="button"
          disabled
          className="mb-6 w-full rounded-xl border border-line bg-paper px-4 py-3 text-[13px] font-semibold text-ink-muted opacity-60 cursor-default"
        >
          Current plan
        </button>
      ) : (
        <button
          ref={upgradeRef}
          type="button"
          disabled={busy}
          onClick={onUpgrade}
          className={cn(
            "press ring-focus mb-6 w-full rounded-xl px-4 py-3 text-[13px] font-semibold transition-colors disabled:opacity-40 disabled:cursor-not-allowed",
            tier.highlight
              ? "bg-ink text-paper hover:bg-ink/90"
              : "border border-line bg-paper text-ink hover:bg-state-hover"
          )}
        >
          {busy && checkingOut ? "Opening…" : (
            <span className="inline-flex items-center justify-center gap-1.5">
              {isPaid && tier.id !== "max" ? `Switch to ${tier.name}` : tier.cta}
              <ArrowUpRight className="h-3.5 w-3.5" />
            </span>
          )}
        </button>
      )}

      {/* Features */}
      <ul className="mt-auto space-y-3">
        {tier.features.map((feature) => (
          <li key={feature} className="flex items-start gap-2.5 text-[13px] text-ink-soft">
            <Check className="mt-0.5 h-4 w-4 shrink-0 text-ink-muted" />
            {feature}
          </li>
        ))}
      </ul>
      </div>
    </DistortionWave>
    </div>
  );
}

function CheckoutWaiting({ opening, onCancel }: { opening: boolean; onCancel: () => void }) {
  return (
    <div className="flex h-full w-full flex-col items-center justify-center gap-3 bg-paper-raised px-7 text-center">
      <span className="shimmer-text-slow font-serif text-[22px] tracking-tight">
        {opening ? "Opening checkout…" : "Finish paying in your browser"}
      </span>
      <p className="max-w-[220px] text-[12.5px] leading-5 text-ink-muted">
        Your plan changes here as soon as the payment goes through.
      </p>
      {!opening && (
        <button
          type="button"
          onClick={onCancel}
          className="press ring-focus mt-2 rounded-xl border border-line bg-paper px-4 py-2 text-[12.5px] font-medium text-ink hover:bg-state-hover"
        >
          Back to plans
        </button>
      )}
    </div>
  );
}
