// THE-241: a reply can hold cards, stat tiles, a table, a list and choices
// (a ```ui block, one JSON object per line). Checks: each draws in light and
// dark and in a narrow window, nothing shows as raw JSON while it streams,
// tiles show before the reply ends, a tapped choice is sent as the person's
// reply, and the axe scan finds nothing.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { openApp, send, waitForTurnEnd } from "./helpers";

for (const { dark, width } of [
  { dark: false, width: 1280 },
  { dark: true, width: 1280 },
  { dark: false, width: 560 },
]) {
  const theme = dark ? "dark" : "light";
  test(`cards, tiles, tables and choices draw in a reply (${theme}, ${width}px)`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 800 });
    await openApp(page, { dark });
    await send(page, "[e2e:ui] Which plan should I be on?");
    await expect(page.getByText("Which one should I set up?")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);

    const block = page.locator('[data-kind="ui-block"]');
    await expect(block.getByText("$1,240")).toBeVisible();
    await expect(block.getByText("Switch to the yearly plan")).toBeVisible();
    await expect(block.getByRole("cell", { name: "$190" })).toBeVisible();
    await expect(block.getByText("Streaming music")).toBeVisible();
    await expect(page.getByText(/"type"/)).toHaveCount(0);
    await block.evaluate((e) => e.scrollIntoView({ block: "center" }));
    await testInfo.attach(`ui-${theme}-${width}`, { body: await block.screenshot(), contentType: "image/png" });

    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, "page scrolls sideways").toBeLessThanOrEqual(0);

    const results = await new AxeBuilder({ page })
      .include('[data-kind="ui-block"]')
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    expect(results.violations.map((v) => `${v.id}: ${v.nodes.length} (${v.nodes[0]?.target})`)).toEqual([]);

    // A tap answers: the choice goes out as the person's reply, and the choices lock.
    await block.getByRole("button", { name: "Switch to yearly" }).click();
    await expect(page.getByText("Done: you're on the yearly plan.")).toBeVisible({ timeout: 30_000 });
    await expect(block.getByRole("button", { name: "Keep monthly", exact: true })).toBeDisabled();
  });
}

test("a ui block draws piece by piece while it streams, never as JSON", async ({ page }) => {
  await openApp(page);
  await send(page, "[e2e:ui-slow] Which plan should I be on?");
  // The tiles are up while the rest of the reply is still coming.
  await expect(page.locator('[data-kind="ui-block"]').getByText("$1,240")).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Stop", exact: true })).toBeVisible();
  await expect(page.getByText(/"type"/)).toHaveCount(0);
  // Choices can't be tapped until the reply is done.
  const choice = page.getByRole("button", { name: "Keep monthly", exact: true });
  await expect(choice).toBeVisible({ timeout: 30_000 });
  await expect(choice).toBeDisabled();
  await waitForTurnEnd(page);
  await expect(choice).toBeEnabled();
});
