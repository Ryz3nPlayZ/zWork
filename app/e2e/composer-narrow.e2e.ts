// THE-183 / #368: in a narrow window the home composer's toolbar drew the
// crew picker under the model picker ("zWork Crew Medium" in one spot). Every
// control in the toolbar must keep its own space inside the composer, and the
// greeting must not be clipped.
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

for (const { dark, width } of [
  { dark: false, width: 1280 },
  { dark: true, width: 900 },
  { dark: false, width: 720 },
  { dark: true, width: 560 },
]) {
  test(`home composer toolbar doesn't overlap at ${width}px (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 700 });
    await openApp(page, { dark });

    const security = page.getByRole("button", { name: /^Security preset: / });
    await expect(security).toBeVisible();
    // Labels show when there's room and hide when there isn't (not just "never overlap").
    const securityLabel = security.getByText((await security.getAttribute("title"))!, { exact: true });
    const effortLabel = page.getByRole("button", { name: /E2E model/ }).getByText(/^(Low|Medium|High|Extra|Max)$/);
    if (width >= 1280) {
      await expect(securityLabel).toBeVisible();
      await expect(effortLabel).toBeVisible();
    } else if (width <= 560) {
      await expect(securityLabel).toBeHidden();
      await expect(effortLabel).toBeHidden();
    }
    const row = security.locator("xpath=ancestor::div[contains(@class,'justify-between')][1]");
    const composer = row.locator("xpath=..");
    const outer = (await composer.boundingBox())!;

    const buttons = row.locator("button:visible");
    const boxes: { name: string; x: number; right: number }[] = [];
    for (let i = 0; i < (await buttons.count()); i++) {
      const b = buttons.nth(i);
      const box = (await b.boundingBox())!;
      const name = (await b.getAttribute("aria-label")) || (await b.innerText()).trim();
      boxes.push({ name, x: box.x, right: box.x + box.width });
      expect(box.x, `${name} starts inside the composer`).toBeGreaterThanOrEqual(outer.x - 0.5);
      expect(box.x + box.width, `${name} ends inside the composer`).toBeLessThanOrEqual(outer.x + outer.width + 0.5);
      // Text inside a control stays inside it (clipped with an ellipsis is fine, spilling out isn't).
      const spills = await b.evaluate((el) => {
        const r = el.getBoundingClientRect();
        return [...el.querySelectorAll("span")].some((s) => {
          const q = s.getBoundingClientRect();
          return q.width > 0 && (q.left < r.left - 0.5 || q.right > r.right + 0.5);
        });
      });
      expect(spills, `${name} text stays inside its button`).toBe(false);
    }
    boxes.sort((a, b) => a.x - b.x);
    for (let i = 1; i < boxes.length; i++) {
      expect(boxes[i].x, `${boxes[i].name} overlaps ${boxes[i - 1].name}`).toBeGreaterThanOrEqual(boxes[i - 1].right - 0.5);
    }

    const h1 = page.locator("h1").first();
    const clipped = await h1.evaluate((el) => el.scrollWidth > el.clientWidth + 1);
    expect(clipped, "greeting isn't clipped").toBe(false);

    await shot(page, testInfo, `composer-${dark ? "dark" : "light"}-${width}`);
  });
}
