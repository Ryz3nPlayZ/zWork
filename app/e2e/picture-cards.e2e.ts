// THE-264: "find some modern hotels in Shanghai" came back as a table. Places,
// products and people now come as a row of cards: the picture their own page
// shares, a few facts, and a link to it. Pictures come through the engine, and
// only for pages it read or found; a card without one still looks finished.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

for (const { dark, width, height } of [
  { dark: false, width: 1280, height: 800 },
  { dark: true, width: 1280, height: 800 },
  { dark: false, width: 560, height: 700 },
]) {
  const label = `${dark ? "dark" : "light"}, ${width}px`;
  test(`hotels come as a row of picture cards (${label})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    const asked: string[] = [];
    page.on("request", (r) => asked.push(r.url()));
    await openApp(page, { dark });
    await send(page, "[e2e:picks] Find some modern hotels in Shanghai");
    await expect(page.getByText("Shall I check dates for one of them?")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);

    const block = page.locator('[data-kind="ui-block"]');
    const cards = block.getByRole("listitem");
    await expect(cards).toHaveCount(5);
    const first = block.getByRole("link", { name: /The Middle House/ });
    await expect(first).toHaveAttribute("href", /\/hotels\/middle$/);
    await expect.poll(() => first.locator("img").evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(320);
    await expect(block.locator("img")).toHaveCount(1);
    expect(asked.filter((u) => u.includes("/hotels/") && !u.includes("/api/")), "the window loads nothing from the web itself").toEqual([]);
    // The last one has no page: it is a card, not a link.
    await expect(cards.last()).toContainText("Lane 88");
    await expect(cards.last().getByRole("link")).toHaveCount(0);
    await shot(page, testInfo, `picks-${label}`);

    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, "page scrolls sideways").toBeLessThanOrEqual(0);
    await cards.last().scrollIntoViewIfNeeded();
    await expect(cards.last()).toBeInViewport({ ratio: 0.95 });
    const results = await new AxeBuilder({ page })
      .include('[data-kind="ui-block"]')
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    expect(results.violations.map((v) => `${v.id}: ${v.nodes.length} (${v.nodes[0]?.target})`)).toEqual([]);

    // Still there after a reload.
    await page.reload();
    await page.getByRole("button", { name: /^Five modern hotels/ }).first().click();
    await expect.poll(() => first.locator("img").evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(320);
  });
}

test("cards for pages zWork never read go without pictures, not with empty frames", async ({ page }, testInfo) => {
  await openApp(page);
  await send(page, "[e2e:picks-bare] Hotels again");
  await waitForTurnEnd(page);
  const block = page.locator('[data-kind="ui-block"]');
  await expect(block.getByRole("listitem")).toHaveCount(5);
  await expect(block.locator(".aspect-\\[4\\/3\\]")).toHaveCount(0);
  await shot(page, testInfo, "picks-bare");

  // Copied into an email, the cards are words and links, not code.
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.getByText("Shall I check dates").hover();
  await page.getByRole("button", { name: "Copy", exact: true }).last().click();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toMatch(/- \[The Middle House\]\(http\S+\)\. Jing'an, 4\.7 stars, \$310/);
  expect(copied).not.toContain('"type"');
});
