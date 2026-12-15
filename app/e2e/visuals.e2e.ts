// THE-110: charts and diagrams drawn inside a reply. The reply is the owner's
// screenshot case (a physics flowchart, two subgraphs, math-ish labels) plus a
// bar, a donut and a two-series line chart, and one broken chart.
// Checks: they draw in light and dark and in a narrow window, nothing reads as
// a code widget (no "MERMAID" label), the source is one quiet click away, a
// broken chart says so quietly, a streaming block shows a placeholder instead
// of raw JSON, and the axe scan finds nothing in them.
import { writeFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, send, waitForTurnEnd } from "./helpers";

/** Attaches a screenshot of one element and keeps a copy in test-results for review. */
async function snap(page: Page, testInfo: TestInfo, el: ReturnType<Page["locator"]>, name: string) {
  // Centre it: the composer floats over the bottom of the chat.
  await el.evaluate((e) => e.scrollIntoView({ block: "center" }));
  const body = await el.screenshot();
  await testInfo.attach(name, { body, contentType: "image/png" });
  await page.screenshot({ path: testInfo.outputPath(`${name}-window.png`) });
  writeFileSync(testInfo.outputPath(`${name}.png`), body);
}

for (const { dark, width } of [
  { dark: false, width: 1280 },
  { dark: true, width: 1280 },
  { dark: false, width: 560 },
  { dark: true, width: 560 },
]) {
  const theme = dark ? "dark" : "light";
  test(`charts and diagrams draw in a reply (${theme}, ${width}px)`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 800 });
    await openApp(page, { dark });
    await send(page, "[e2e:visuals] Chart my spending and draw the forces on the swing.");
    await expect(page.getByText("Rent is most of it")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);

    const diagram = page.locator('figure[data-kind="diagram"]').first();
    await expect(diagram.locator("svg[id^=zw-diagram]")).toBeVisible({ timeout: 15_000 });
    await snap(page, testInfo, diagram, `diagram-${theme}-${width}`);

    // Part of the message, not a code widget.
    await expect(page.getByText(/^mermaid$/i)).toHaveCount(0);
    // Math in labels: $$…$$ goes through KaTeX, F_c gets a real subscript.
    await expect(diagram.locator(".katex").first()).toBeVisible();
    await expect(diagram.locator("sub", { hasText: "c" }).first()).toBeAttached();
    // Sized to its content: no tall empty box around a small diagram.
    const svgBox = (await diagram.locator("svg[id^=zw-diagram]").first().boundingBox())!;
    const figBox = (await diagram.boundingBox())!;
    expect(figBox.height - svgBox.height, "padding around the diagram").toBeLessThan(80);

    // The source is one quiet click away, and the diagram comes back.
    await diagram.hover();
    await diagram.getByRole("button", { name: "Show source" }).click();
    await expect(diagram.getByText("flowchart LR")).toBeVisible();
    await expect(diagram.getByRole("button", { name: "Copy source" })).toBeVisible();
    await diagram.getByRole("button", { name: "Show diagram" }).click();
    await expect(diagram.locator("svg[id^=zw-diagram]").first()).toBeVisible();

    const charts = page.locator('figure[data-kind="chart"]');
    await expect(charts).toHaveCount(3);
    const bar = charts.filter({ hasText: "Spending by category" });
    await expect(bar.locator("svg").first()).toBeVisible();
    await snap(page, testInfo, bar, `bar-${theme}-${width}`);
    await snap(page, testInfo, charts.filter({ hasText: "Share of the month" }), `donut-${theme}-${width}`);
    const line = charts.filter({ hasText: "Food over six months" });
    await snap(page, testInfo, line, `line-${theme}-${width}`);

    // Hover shows the value.
    const firstBar = bar.locator(".recharts-bar-rectangle").first();
    await firstBar.hover();
    await expect(bar.locator('[role="tooltip"]')).toContainText("$1,450");

    // Every chart has a table for screen readers and anyone who wants the numbers.
    await bar.getByRole("button", { name: "Show as table" }).click();
    await expect(bar.getByRole("table").getByRole("cell", { name: "Rent" })).toBeVisible();
    await bar.getByRole("button", { name: "Show as chart" }).click();

    // A broken chart is a quiet note with its source, and the rest of the reply still draws.
    const broken = page.locator('[data-kind="chart-error"]');
    await expect(broken.getByText("Couldn't draw this chart")).toBeVisible();
    await expect(broken.getByText(/not a list/)).toBeVisible();
    await snap(page, testInfo, broken, `broken-${theme}-${width}`);

    // Nothing pushes the chat sideways.
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, "page scrolls sideways").toBeLessThanOrEqual(0);

    const results = await new AxeBuilder({ page })
      .include('[data-kind="diagram"]')
      .include('[data-kind="chart"]')
      .include('[data-kind="chart-error"]')
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    expect(results.violations.map((v) => `${v.id}: ${v.nodes.length} (${v.nodes[0]?.target})`)).toEqual([]);
  });
}

test("a chart or diagram still streaming shows a placeholder, not its source", async ({ page }) => {
  await openApp(page);
  await send(page, "[e2e:visuals-slow] Chart my spending.");
  const placeholder = page.getByText(/^Drawing (the|a) (chart|diagram)…$/).first();
  await expect(placeholder).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText("flowchart LR")).toHaveCount(0);
  await expect(page.getByText(/"series"/)).toHaveCount(0);
  await expect(page.getByText("Rent is most of it")).toBeVisible({ timeout: 40_000 });
  await waitForTurnEnd(page);
  await expect(page.locator('figure[data-kind="chart"]')).toHaveCount(3);
  await expect(page.getByText("Couldn't draw this chart")).toHaveCount(1);
});
