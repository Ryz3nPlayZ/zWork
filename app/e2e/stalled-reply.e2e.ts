// An AI service that stops halfway without hanging up used to leave the chat
// "in progress" for good, with every new message waiting behind it.
import { expect, test } from "./test";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

test("a reply that stops halfway is asked for again, and the new one replaces it", async ({ page }, testInfo) => {
  await openApp(page);
  await send(page, "[e2e:stall] Tell me everything.");
  await expect(page.getByText("Only half of")).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText("All of it this time.")).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText("Only half of")).toHaveCount(0);
  await waitForTurnEnd(page);
  await shot(page, testInfo, "stalled-reply-recovered");
  // And it was saved that way.
  await page.reload();
  await page.getByRole("button", { name: /^(E2E chat|All of it this time|\[e2e:stall\])/ }).first().click();
  await expect(page.getByText("All of it this time.")).toBeVisible();
  await expect(page.getByText("Only half of")).toHaveCount(0);
});
