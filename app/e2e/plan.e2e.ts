// The plan page for someone who already pays. Every plan's button opens the page
// where they change the plan they have: Stripe (played by a stand-in here) and the
// server decide that, see cloud-src/api/payment-check.py. The page has to name the
// step right and never call a smaller plan an upgrade.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

const STRIPE = "https://stripe.example";

async function openPlans(page: Page, tier: string, dark = false) {
  const asked: string[] = [];
  await page.route("https://api.tryzwork.app/api/session", (r) => r.fulfill({ json: { user_id: "e2e", email: "e2e@example.invalid", name: "E2E", tier } }));
  await page.route("https://api.tryzwork.app/api/billing/*", (r) => {
    const kind = new URL(r.request().url()).pathname.split("/").pop()!;
    asked.push(kind === "checkout" ? `checkout ${r.request().postDataJSON().tier}` : kind);
    return r.fulfill({ json: { url: `${STRIPE}/${kind}` } });
  });
  await page.route(`${STRIPE}/**`, (r) => r.fulfill({ contentType: "text/html", body: "<h1>Stripe</h1>" }));
  await openApp(page, { dark, waitForModel: false });
  await page.goto("/plan");
  await page.evaluate(() => window.dispatchEvent(new Event("zwork:cloud-auth-changed")));
  await expect(page.getByRole("heading", { name: "Pricing" })).toBeVisible();
  return asked;
}

for (const { tier, dark, size, buttons } of [
  { tier: "pro", dark: false, size: { width: 1280, height: 800 }, buttons: ["Switch to Free", "Manage billing", "Upgrade to Max"] },
  { tier: "max", dark: true, size: { width: 1100, height: 560 }, buttons: ["Switch to Free", "Switch to Pro", "Manage billing"] },
]) {
  test(`plans for someone on ${tier}: what each button is called and where it leads`, async ({ page }, testInfo) => {
    await page.setViewportSize(size);
    const asked = await openPlans(page, tier, dark);
    for (const name of buttons) await expect(page.getByRole("button", { name })).toBeVisible();
    await expect(page.getByRole("button", { name: /Get started|Upgrade to Pro/ })).toHaveCount(0);
    await shot(page, testInfo, `plans-${tier}-${dark ? "dark" : "light"}`);
    const scan = await new AxeBuilder({ page }).include("main").withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
    expect(scan.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);

    const other = tier === "pro" ? "Upgrade to Max" : "Switch to Pro";
    await page.getByRole("button", { name: other }).click();
    await expect(page.getByRole("heading", { name: "Stripe" })).toBeVisible();
    expect(asked).toEqual([`checkout ${tier === "pro" ? "max" : "pro"}`]);
    await openPlans(page, tier, dark).then(async (again) => {
      await page.getByRole("button", { name: "Switch to Free" }).click();
      await expect(page.getByRole("heading", { name: "Stripe" })).toBeVisible();
      expect(again, "leaving a plan happens on the billing page").toEqual(["portal"]);
    });
  });
}

test("back from Stripe: it says what happened, without claiming an upgrade", async ({ page }, testInfo) => {
  await openPlans(page, "pro");
  await page.goto("/billing/success");
  await expect(page.getByText("All done. Your plan updates here in a moment.")).toBeVisible();
  await page.goto("/billing/cancel");
  await expect(page.getByText("Your plan stays as it is. Nothing was charged.")).toBeVisible();
  // The browser tab of someone who uses the desktop app.
  await page.goto("/billing/success?from=desktop");
  await expect(page.getByRole("heading", { name: "You're all set" })).toBeVisible();
  await shot(page, testInfo, "plans-return-desktop");
});
