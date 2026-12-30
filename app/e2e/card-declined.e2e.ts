// A declined card used to be silent: Stripe tried for a few weeks, then the plan
// was gone. The account server and Stripe are stand-ins; the app is the real one.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, shot } from "./helpers";

const STRIPE = "https://stripe.example/billing";

/** Signs in as someone with this plan; the returned object can change it later. */
async function account(page: Page, tier: string, subscription_status: string | null) {
  const now = { user_id: "e2e", email: "e2e@example.invalid", name: "E2E", tier, subscription_status, portal: "ok" };
  await page.route("https://api.tryzwork.app/api/session", (r) => r.fulfill({ json: now }));
  await page.route("https://api.tryzwork.app/api/billing/portal", (r) => (now.portal === "ok" ? r.fulfill({ json: { url: STRIPE } }) : r.abort()));
  await page.context().route(`${STRIPE}**`, (r) => r.fulfill({ contentType: "text/html", body: "<h1>Stripe</h1>" }));
  return now;
}
const signIn = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event("zwork:cloud-auth-changed")));

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 560, height: 560 } },
]) {
  test(`a declined card says so, and goes away once it's paid (${dark ? "dark, small window" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize(size);
    const me = await account(page, "pro", "past_due");
    await openApp(page, { dark, waitForModel: false });
    await signIn(page);
    const notice = page.getByRole("status").filter({ hasText: "Your last payment didn't go through. Update your card to keep Pro." });
    await expect(notice).toBeVisible();
    const update = notice.getByRole("button", { name: "Update card" });
    await expectInsideViewport(page, update, "the button");
    await expectInsideViewport(page, composer(page), "the message box");
    await shot(page, testInfo, `card-declined-${dark ? "dark" : "light"}`);
    const scan = await new AxeBuilder({ page }).include('[role="status"]').withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
    expect(scan.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);

    // No connection: it says so and can be tried again.
    me.portal = "down";
    await update.click();
    await expect(page.getByText("Your billing page didn't open. Check your connection and try again.")).toBeVisible();
    me.portal = "ok";
    const stripe = page.context().waitForEvent("page");
    await page.getByRole("button", { name: "Update card" }).click();
    await expect((await stripe).getByRole("heading", { name: "Stripe" })).toBeVisible();
    me.subscription_status = "active";
    await expect(page.getByRole("button", { name: "Update card" })).toHaveCount(0, { timeout: 15_000 });
  });
}

test("someone who fell back to Free hears why; a paid or free plan hears nothing", async ({ page }) => {
  const me = await account(page, "free", "unpaid");
  await openApp(page, { waitForModel: false });
  await signIn(page);
  await expect(page.getByText("so you're on Free for now. Update your card to get your plan back.")).toBeVisible();
  await page.getByRole("button", { name: "Hide this until zWork opens again" }).click();
  await expect(page.getByRole("button", { name: "Update card" })).toHaveCount(0);
  for (const status of ["active", "canceled", null]) {
    me.subscription_status = status;
    await page.reload();
    await signIn(page);
    await expect(composer(page)).toBeVisible();
    await expect(page.getByRole("button", { name: "Update card" })).toHaveCount(0);
  }
});
