// Privacy mask (THE-127): a card number in a message reaches the model only
// as a stand-in like [[card-1]], the person still sees the real number in the
// reply and in what zWork ran, and one switch in Settings > Privacy turns it off.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const card = "4111 1111 1111 1111";

test("a card number reaches the model as a stand-in and comes back real", async ({ page, request }, testInfo) => {
  await request.put(`${backend}/api/settings`, { headers, data: { privacy_mask: true } });
  await openApp(page);
  await send(page, `[e2e:mask] Save my card ${card} please.`);
  // The model only had [[card-1]]; the reply and the command show the real number.
  await expect(page.getByText(`Saved ${card} for you.`)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(REPLIES.maskLeaked)).toHaveCount(0);
  await expect(page.getByText("[[card-1]]")).toHaveCount(0);
  await page.getByRole("button", { name: /1 step/ }).click();
  await expect(page.getByText(`Ran a command: echo ${card}`)).toBeVisible();
  await shot(page, testInfo, "privacy-mask-reply");
});

for (const dark of [false, true]) {
  test(`the privacy mask switch turns it off (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await request.put(`${backend}/api/settings`, { headers, data: { privacy_mask: true } });
    try {
      await openApp(page, { dark });
      await openSettings(page);
      await page.getByRole("button", { name: /^Privacy/ }).click();
      const toggle = page.getByRole("switch", { name: "Hide keys and card numbers from AI models" });
      await expect(toggle).toHaveAttribute("aria-checked", "true");
      await shot(page, testInfo, `privacy-mask-switch-${dark ? "dark" : "light"}`);
      const axe = await new AxeBuilder({ page })
        .include('[role="switch"][aria-label="Hide keys and card numbers from AI models"]')
        .analyze();
      expect(axe.violations).toEqual([]);

      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).privacy_mask)
        .toBe(false);

      if (!dark) {
        // Off means the model gets the message as typed.
        await openApp(page, { dark });
        await send(page, `[e2e:mask] Save my card ${card} please.`);
        await expect(page.getByText(REPLIES.maskLeaked)).toBeVisible({ timeout: 30_000 });
      }
    } finally {
      await request.put(`${backend}/api/settings`, { headers, data: { privacy_mask: true } });
    }
  });
}
