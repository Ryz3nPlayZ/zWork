// zWork free: the hosted model that only runs on free models. The menu names
// it "zWork free" with a tag saying it doesn't use the allowance and may train
// on what you send, and the first pick shows that warning once.
// Real UI and backend; the hosted models only need a stand-in zWork sign-in.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const TAG = "Doesn't use your allowance · may train on your data";

async function settled(page: Page) {
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity),
  );
}

async function signInEngine(request: APIRequestContext, token: string) {
  await request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: token } } });
}

const modelMenu = (page: Page) => page.getByRole("listbox").first();
const trigger = (page: Page, name: RegExp) => page.getByRole("button", { name }).first();

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 1100, height: 560 } }, // a short window: little room above the composer
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`zWork free shows its tag, and the first pick warns once (${label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(60_000);
    await signInEngine(request, "e2e-stand-in");
    try {
      await page.setViewportSize(size);
      await openApp(page, { dark });

      await trigger(page, /E2E model/).click();
      const free = modelMenu(page).getByRole("option", { name: /zWork free/ });
      await expect(free).toBeVisible({ timeout: 15_000 });
      // The whole tag is readable: it wraps instead of being cut off.
      await expect(free).toContainText(TAG);
      const tag = free.getByText(TAG);
      expect(await tag.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      await expectInsideViewport(page, modelMenu(page), "model menu");
      await settled(page);
      await shot(page, testInfo, `model-menu-zwork-free-${dark ? "dark" : "light"}`);
      // Scan only the zWork free row: other rows' muted subtitles have a known,
      // separate contrast gap on the raised menu that this change doesn't touch.
      await free.evaluate((el) => el.setAttribute("data-e2e-free-row", ""));
      const menuScan = await new AxeBuilder({ page }).include("[data-e2e-free-row]").withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
      expect(menuScan.violations.filter((v) => v.id === "color-contrast").flatMap((v) => v.nodes.map((n) => `${n.target} ${n.failureSummary}`))).toEqual([]);

      // Backing out of the warning leaves the model as it was.
      await free.click();
      const notice = page.getByRole("alertdialog", { name: "Before you use zWork free" });
      await expect(notice).toBeVisible();
      await expect(notice).toContainText("doesn't use your allowance");
      await expect(notice).toContainText("may train their models on what you send");
      await expectInsideViewport(page, notice, "zWork free notice");
      await settled(page);
      await shot(page, testInfo, `zwork-free-notice-${dark ? "dark" : "light"}`);
      const scan = await new AxeBuilder({ page }).include('[role="alertdialog"]').withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
      expect(scan.violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target} ${n.failureSummary}`))).toEqual([]);
      await notice.getByRole("button", { name: "Cancel" }).click();
      await expect(notice).toHaveCount(0);
      await expect(trigger(page, /E2E model/)).toBeVisible();

      // Accepting picks it.
      await trigger(page, /E2E model/).click();
      await modelMenu(page).getByRole("option", { name: /zWork free/ }).click();
      await notice.getByRole("button", { name: "I understand" }).click();
      await expect(trigger(page, /zWork free/)).toBeVisible();

      // It only asks once, also after a reload.
      await trigger(page, /zWork free/).click();
      // With a hosted model picked, your own models sit one step in, under "Your models".
      await page.getByRole("button", { name: /Your models/ }).click();
      await page.getByRole("listbox", { name: "Your models" }).getByRole("option", { name: /E2E model/ }).click();
      await page.reload();
      await trigger(page, /E2E model/).click();
      await modelMenu(page).getByRole("option", { name: /zWork free/ }).click();
      await expect(trigger(page, /zWork free/)).toBeVisible();
      await expect(notice).toHaveCount(0);
    } finally {
      await signInEngine(request, "");
    }
  });
}
