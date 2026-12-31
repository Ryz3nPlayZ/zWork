// THE-158: in a narrow or short window the Settings section tabs once filled
// the page. Below the wide layout they sit in one horizontal strip that
// scrolls sideways; this checks the strip stays a thin band, every section is
// still reachable, and the section's content gets the rest of the window.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

for (const { dark, size } of [
  { dark: false, size: { width: 720, height: 560 } },
  { dark: true, size: { width: 720, height: 560 } },
  { dark: false, size: { width: 900, height: 500 } },
  { dark: true, size: { width: 800, height: 600 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`Settings tabs stay a thin strip in a small window (${label})`, async ({ page }, testInfo) => {
    test.setTimeout(60_000);
    await page.setViewportSize(size);
    await openApp(page, { dark });
    await openSettings(page);

    const nav = page.locator("nav").filter({ has: page.getByRole("searchbox", { name: "Search settings" }) });
    const content = nav.locator("xpath=following-sibling::div[1]");
    await expect(nav).toBeVisible();
    await expectInsideViewport(page, nav, "Settings tabs");

    const tabs = nav.locator("button[data-glide]");
    const count = await tabs.count();
    expect(count).toBeGreaterThan(5);
    const navBox = (await nav.boundingBox())!;
    // One row of tabs, not a wall of them.
    expect(navBox.height, "the tab strip should be one row").toBeLessThan(100);

    for (let i = 0; i < count; i++) {
      const tab = tabs.nth(i);
      const name = (await tab.innerText()).trim();
      await tab.scrollIntoViewIfNeeded();
      await tab.click();
      await expect(tab, `${name} should open`).toHaveAttribute("aria-current", "page");
      await expectInsideViewport(page, tab, `${name} tab`);
      // The strip didn't grow, and the content keeps most of the window.
      expect((await nav.boundingBox())!.height, `tab strip after ${name}`).toBeLessThan(100);
      const box = (await content.boundingBox())!;
      expect(box.height, `${name} content height`).toBeGreaterThan(size.height * 0.6);
      expect(box.width, `${name} content width`).toBeGreaterThan(size.width * 0.5);
      if (i === 0) await shot(page, testInfo, `settings-narrow-first-${dark ? "dark" : "light"}-${size.width}x${size.height}`);
    }
    await shot(page, testInfo, `settings-narrow-last-${dark ? "dark" : "light"}-${size.width}x${size.height}`);
  });
}

// A search pick opens a section whose tab can sit past the edge of the strip;
// the strip scrolls so the open tab shows (PR 351 review follow-up).
for (const dark of [false, true]) {
  test(`a search pick scrolls its tab into the narrow strip (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 720, height: 560 });
    await openApp(page, { dark });
    await openSettings(page);

    const nav = page.locator("nav").filter({ has: page.getByRole("searchbox", { name: "Search settings" }) });
    const tabs = nav.locator("button[data-glide]");
    const last = (await tabs.last().innerText()).trim();
    const navBox = (await nav.boundingBox())!;
    expect((await tabs.last().boundingBox())!.x, "the last tab starts off-screen").toBeGreaterThan(navBox.x + navBox.width);

    await page.getByRole("searchbox", { name: "Search settings" }).fill(last);
    await page.getByRole("searchbox", { name: "Search settings" }).press("Enter");
    const active = nav.locator('[aria-current="page"]');
    await expect(active).toHaveText(last);
    // Wait out the smooth scroll, then the whole tab is inside the strip.
    await expect
      .poll(async () => {
        const t = (await active.boundingBox())!;
        return t.x >= navBox.x - 1 && t.x + t.width <= navBox.x + navBox.width + 1;
      }, { message: `${last} tab inside the strip` })
      .toBe(true);
    await shot(page, testInfo, `settings-narrow-search-pick-${dark ? "dark" : "light"}`);
  });
}

// The hover highlight sat on the search result that was clicked. When the full
// list came back it stayed there, as a grey box across two unrelated rows.
for (const dark of [false, true]) {
  test(`picking a search result leaves no stray highlight behind (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openApp(page, { dark });
    await openSettings(page);
    const search = page.getByRole("searchbox", { name: "Search settings" });
    const nav = page.locator("nav").filter({ has: search });
    await search.fill("Saved memories");
    await nav.locator("button[data-glide]").first().click();
    await expect(nav.locator('[aria-current="page"]')).toHaveText("Memory");
    await page.waitForTimeout(500); // the highlight's own fade

    // Either nothing is lit, or exactly the row under the pointer is.
    const stray = await nav.evaluate((el) => {
      const lit = el.querySelector<HTMLElement>("[data-glide-highlight]")!;
      if (getComputedStyle(lit).backgroundColor === "rgba(0, 0, 0, 0)") return false;
      const a = lit.getBoundingClientRect();
      return ![...el.querySelectorAll("[data-glide]")].some((row) => {
        const b = row.getBoundingClientRect();
        return Math.abs(a.top - b.top) < 1.5 && Math.abs(a.height - b.height) < 1.5;
      });
    });
    expect(stray, "a highlight that belongs to no row").toBe(false);
    await shot(page, testInfo, `settings-search-picked-${dark ? "dark" : "light"}`);
  });
}
