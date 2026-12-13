// v0.8.2 bug: in a narrow window the stock header's "USD ▲43.02 (14.55%) past 6 months"
// line ran underneath the Watch / Compare / Alert buttons. The price line must wrap
// (or the buttons move below it) so the two never overlap, at any window width.
// The finance routes are mocked: the real ones need the internet.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

async function mockFinance(page: Page) {
  const quote = { symbol: "AAPL", name: "Apple Inc.", currency: "USD", price: 338.72, previousClose: 295.7, change: 43.02, changePct: 14.55, exchange: "NasdaqGS", type: "EQUITY", marketTime: 1_780_000_000 };
  const day = 86_400;
  const points = Array.from({ length: 30 }, (_, i) => ({ t: 1_765_000_000 + i * day, o: 295.7, h: 340, l: 290, c: 295.7 + (43.02 * i) / 29, v: 1000 }));
  await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: [quote] }));
  await page.route((u) => u.pathname === "/api/finance/chart", (r) => r.fulfill({ json: { ...quote, range: "6mo", points } }));
  await page.route((u) => u.pathname === "/api/finance/search", (r) => r.fulfill({ json: [{ symbol: "AAPL", name: "Apple Inc.", exchange: "NasdaqGS", type: "EQUITY" }] }));
}

async function openApple(page: Page) {
  await page.evaluate(() => {
    localStorage.setItem("zwork.sidebar.finance", "on");
    localStorage.setItem("zwork.financePrefs", JSON.stringify({ range: "6mo" }));
  });
  await page.reload();
  await page.getByRole("button", { name: "Finance", exact: true }).first().click();
  await page.getByTitle("Find a stock ( / )").click();
  await page.getByRole("textbox", { name: "Go to a stock or ask a question" }).fill("aapl");
  await page.getByRole("option").first().click();
  await expect(page.getByRole("heading", { name: "Apple Inc.", level: 1 })).toBeVisible();
}

for (const { dark, width } of [
  { dark: false, width: 1280 },
  { dark: false, width: 1000 },
  { dark: true, width: 860 }, // the smallest window the app allows
  { dark: false, width: 720 }, // below that, to be safe
]) {
  test(`the stock header's price line stays clear of its buttons at ${width}px (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 700 });
    await mockFinance(page);
    await openApp(page, { dark });
    await openApple(page);

    const change = page.getByText("past 6 months");
    await expect(change).toBeVisible();
    const header = page.getByRole("heading", { name: "Apple Inc.", level: 1 }).locator("xpath=ancestor::header[1]");
    const names = ["Watch", "Compare", "Alert"];
    const rects = [];
    const line = (await change.boundingBox())!;
    for (const n of names) {
      const b = (await header.getByRole("button", { name: new RegExp(`^${n}`) }).boundingBox())!;
      const apart = line.x + line.width <= b.x + 0.5 || b.x + b.width <= line.x + 0.5 || line.y + line.height <= b.y + 0.5 || b.y + b.height <= line.y + 0.5;
      expect(apart, `${n} button overlaps the "past 6 months" text`).toBe(true);
      rects.push(b);
    }
    // Nothing in the header runs past its right edge, and the name is not squeezed to nothing.
    const edge = (await header.boundingBox())!;
    for (const b of rects) expect(b.x + b.width, "a button runs past the header").toBeLessThanOrEqual(edge.x + edge.width + 1);
    expect(line.x + line.width).toBeLessThanOrEqual(edge.x + edge.width + 1);
    expect((await page.getByRole("heading", { name: "Apple Inc.", level: 1 }).boundingBox())!.width, "the company name has no room").toBeGreaterThan(60);
    await shot(page, testInfo, `stock header ${width} ${dark ? "dark" : "light"}`);
  });
}
