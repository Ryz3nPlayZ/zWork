// THE-122: Settings > Usage shows what this month cost on the person's own keys,
// by day and by chat, and a monthly limit. Near the limit a reply carries a
// heads-up; at the limit nothing runs and the chat says how to raise it.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const HELLO = "Hello from the test model. Everything is working."; // fake-model.mjs

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 720, height: 560 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`usage page and the monthly limit (${label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(120_000);
    // A model on the person's own key with a published price (gpt-4.1-mini: $0.40 in, $1.60 out
    // per million), served by the fake model. "[e2e:big-bill]" uses 2M in and 0.5M out: $1.60.
    const settings = await (await request.get(`${backend}/api/settings`, { headers })).json();
    const base = settings.custom_models.find((m: { id: string }) => m.id === "e2e").base_url_override;
    const made = await request.post(`${backend}/api/custom-models`, {
      headers,
      data: { name: "Paid model", shape: "openai", credential: "ollama", model_id: "gpt-4.1-mini", base_url_override: base },
    });
    const paidId: string = (await made.json()).id;
    await request.put(`${backend}/api/settings`, { headers, data: { default_model: paidId, monthly_limit_usd: 0 } });
    // In the chat only: the sidebar shows the last line of group chats, other tests' included.
    const replies = page.getByRole("main").getByText(HELLO);
    const usage = page.locator("[data-e2e-spend]");
    const openUsage = async () => {
      await openSettings(page);
      await page.getByRole("button", { name: /^Usage & plan/ }).click();
      await expect(usage).toBeVisible();
    };

    try {
      await page.setViewportSize(size);
      await openApp(page, { dark, waitForModel: false });
      await expect(page.getByRole("button", { name: /Paid model/ }).first()).toBeVisible({ timeout: 30_000 });
      await send(page, "[e2e:big-bill] Write me a long report.");
      await expect(replies.last()).toBeVisible({ timeout: 30_000 });
      await waitForTurnEnd(page);

      // The page: this month's total, the day it happened, and the chat it came from.
      await openUsage();
      await expect(usage.getByTestId("spend-total")).toHaveText("$1.60");
      await expect(usage.getByText(/tokens|API calls/i)).toHaveCount(0);
      await expect(usage.getByRole("group", { name: /Spending per day/ })).toBeVisible();
      const top = usage.getByRole("list", { name: /by chat/ }).getByRole("listitem").filter({ hasText: "$1.60" });
      await expect(top).toHaveCount(1);
      await expect(usage.getByText("Off", { exact: true })).toBeVisible(); // the limit is off by default
      // The plan comes first on the page, so own-key spending is a scroll away in a short window.
      await usage.getByTestId("spend-total").scrollIntoViewIfNeeded();
      await expectInsideViewport(page, usage.getByTestId("spend-total"), "spend total");
      await shot(page, testInfo, `usage-page-${dark ? "dark" : "light"}`);
      const scan = await new AxeBuilder({ page }).include("[data-e2e-spend]").withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
      expect(scan.violations.map((v) => `${v.id}: ${v.nodes[0]?.target.join(" ")}`)).toEqual([]);

      // A limit just above this month: the badge, and a heads-up on the next reply.
      await page.getByRole("switch", { name: "Stop at a monthly limit" }).click();
      const amount = page.getByLabel("Limit per month");
      await amount.fill("1.9");
      await page.getByRole("button", { name: "Set limit" }).click();
      await expect(usage.getByText("of your $1.90 limit")).toBeVisible();
      await expect(usage.getByText("Almost at your limit")).toBeVisible();
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).monthly_limit_usd)
        .toBe(1.9);
      await shot(page, testInfo, `usage-limit-set-${dark ? "dark" : "light"}`);

      await top.getByRole("button").first().click(); // the top chat opens
      await send(page, "One more thing.");
      await expect(replies).toHaveCount(2, { timeout: 30_000 });
      await waitForTurnEnd(page);
      const note = page.getByText("You've spent $1.60 of your $1.90 monthly limit.");
      await expect(note).toBeVisible();
      await expectInsideViewport(page, note, "near-limit note");

      // At the limit: nothing runs, and the chat says how to raise it.
      await openUsage();
      await amount.fill("1");
      await page.getByRole("button", { name: "Update" }).click();
      await expect(usage.getByText("Limit reached")).toBeVisible();
      await page.getByRole("button", { name: "Back to chat" }).click();
      await send(page, "And another.");
      const card = page.getByTestId("spend-limit-card");
      await expect(card).toContainText("You've reached your monthly limit of $1. Raise it in Settings → Usage.");
      await waitForTurnEnd(page);
      await expect(replies).toHaveCount(2);
      await expectInsideViewport(page, card, "limit card");
      await shot(page, testInfo, `usage-limit-reached-${dark ? "dark" : "light"}`);

      // Its button goes to the Usage page; turning the limit off lets work start again.
      await card.getByRole("button", { name: "Open Usage" }).click();
      await expect(usage).toBeVisible();
      await page.getByRole("switch", { name: "Stop at a monthly limit" }).click();
      await expect(usage.getByText("Off", { exact: true })).toBeVisible();
      await page.getByRole("button", { name: "Back to chat" }).click();
      await send(page, "Now?");
      await expect(replies).toHaveCount(3, { timeout: 30_000 });
      await waitForTurnEnd(page);
      await expect(card).toHaveCount(0);
    } finally {
      // Leave no spend, limit or model behind for the other tests.
      const month = await (await request.get(`${backend}/api/usage/month`, { headers })).json();
      for (const c of month.top_chats ?? []) await request.delete(`${backend}/api/chats/${c.id}`, { headers });
      await request.put(`${backend}/api/settings`, { headers, data: { default_model: "e2e", monthly_limit_usd: 0 } });
      await request.delete(`${backend}/api/custom-models/${paidId}`, { headers });
    }
  });
}
