// The plan page is one click from the account menu ("Upgrade plan" until you pay), and Settings cards
// have an edge you can see in light and dark, not a hairline that vanishes on a dark screen.
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, openSettings, shot as saveShot } from "./helpers";

async function shot(page: Page, testInfo: TestInfo, name: string) {
  await saveShot(page, testInfo, name);
  if (process.env.QA_SHOTS) await page.screenshot({ path: `${process.env.QA_SHOTS}/${name.replace(/[^\w-]+/g, "-")}.png` });
}

/** WCAG contrast of two "rgb(r, g, b)" colours. */
function contrast(a: string, b: string) {
  const lum = (c: string) => {
    const [r, g, bl] = c.match(/\d+(\.\d+)?/g)!.slice(0, 3).map((v) => {
      const x = Number(v) / 255;
      return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";

  test(`the account menu offers the plan page in one click (${theme})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 1000, height: 620 });
    await openApp(page, { dark, waitForModel: false });
    await page.getByTitle(/settings and account$/).click();
    const item = page.getByRole("menu", { name: "Account" }).getByRole("menuitem", { name: "Upgrade plan" });
    await expect(item).toBeVisible();
    await shot(page, testInfo, `account menu upgrade ${theme}`);
    await item.click();
    await expect(page.getByRole("heading", { name: "Pricing" })).toBeVisible({ timeout: 15_000 });
  });

  test(`Settings cards have a visible edge (${theme})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 1100, height: 760 });
    await openApp(page, { dark, waitForModel: false });
    await openSettings(page);
    const card = page.locator('[class*="bg-paper-raised/50"]').first();
    await expect(card).toBeVisible();
    const { border, width, bg } = await card.evaluate((el) => {
      const cs = getComputedStyle(el);
      let p: HTMLElement | null = el.parentElement;
      while (p && getComputedStyle(p).backgroundColor === "rgba(0, 0, 0, 0)") p = p.parentElement;
      return { border: cs.borderTopColor, width: parseFloat(cs.borderTopWidth), bg: getComputedStyle(p ?? document.body).backgroundColor };
    });
    expect(width).toBeGreaterThanOrEqual(1);
    // A decorative edge, not text: just clearly there (the old 0.5px ring at 10% was ~1.05:1).
    expect(contrast(border, bg)).toBeGreaterThan(1.2);
    await shot(page, testInfo, `settings cards ${theme}`);
  });
}
