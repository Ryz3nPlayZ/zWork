// "Your models" opens inside the model menu, one step in, instead of a side
// menu that hung off to the left (THE-145). It stays on screen in a short
// window, and Escape steps back before it closes the menu.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 1100, height: 560 } }, // short, with little room above the composer
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`Your models opens in place and Escape steps back (${label})`, async ({ page }, testInfo) => {
    await page.setViewportSize(size);
    await openApp(page, { dark });

    await page.getByRole("button", { name: /E2E model/ }).first().click();
    const menu = page.getByRole("listbox").first();
    await expect(menu.getByRole("radiogroup", { name: "Effort" })).toBeVisible();

    await menu.getByRole("button", { name: /Your models/ }).click();
    const own = page.getByRole("listbox", { name: "Your models" });
    await expect(own.getByRole("option", { name: /E2E model/ })).toBeVisible();
    await expect(own.getByRole("radiogroup", { name: "Effort" })).toHaveCount(0);
    // One menu, not two side by side.
    await expect(page.getByRole("listbox")).toHaveCount(1);
    await expectInsideViewport(page, own, "Your models");
    await page.waitForTimeout(300);
    await shot(page, testInfo, `your-models-${dark ? "dark" : "light"}`);
    // Scan the new back row; the model rows have a known, separate contrast gap (see free-model.e2e.ts).
    const scan = await new AxeBuilder({ page }).include('[aria-label="Back from Your models"]').withTags(["wcag2a", "wcag2aa"]).analyze();
    expect(scan.violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target} ${n.failureSummary}`))).toEqual([]);

    // The back row returns to zWork's models, with focus back on "Your models".
    await own.getByRole("button", { name: /Your models/ }).click();
    await expect(menu.getByRole("radiogroup", { name: "Effort" })).toBeVisible();
    await expect(menu.getByRole("button", { name: /Your models/ })).toBeFocused();

    // Escape steps back first, then closes.
    await menu.getByRole("button", { name: /Your models/ }).click();
    await expect(page.getByRole("listbox", { name: "Your models" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("listbox").first().getByRole("radiogroup", { name: "Effort" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("listbox")).toHaveCount(0);

    // Picking from it still works.
    await page.getByRole("button", { name: /E2E model/ }).first().click();
    await page.getByRole("listbox").first().getByRole("button", { name: /Your models/ }).click();
    await page.getByRole("listbox", { name: "Your models" }).getByRole("option", { name: /E2E model/ }).click();
    await expect(page.getByRole("listbox")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /E2E model/ }).first()).toBeVisible();
  });
}
