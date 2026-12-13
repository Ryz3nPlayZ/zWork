// v0.8.2 bug: in a narrow window the stock header's "USD ▲43.02 (14.55%) past 6 months"
// line ran underneath the Watch / Compare / Alert buttons. The price line must wrap
// (or the buttons move below it) so the buttons never overlap any text in the header,
// at any window width, with a long company name or a big price, and scrubbing the
// chart must not make the header jump between wrapped and unwrapped.
// The finance routes are mocked: the real ones need the internet.
import type { Locator, Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

interface Stock { symbol: string; name: string; price: number; start: number }
const APPLE: Stock = { symbol: "AAPL", name: "Apple Inc.", price: 338.72, start: 295.7 };
const BERKSHIRE: Stock = { symbol: "BRK-B", name: "Berkshire Hathaway Inc. Class B", price: 1_234_567.89, start: 1_100_000.5 };

async function mockFinance(page: Page, s: Stock) {
  const change = s.price - s.start;
  const quote = { symbol: s.symbol, name: s.name, currency: "USD", price: s.price, previousClose: s.start, change, changePct: (change / s.start) * 100, exchange: "NasdaqGS", type: "EQUITY", marketTime: 1_780_000_000 };
  const day = 86_400;
  const points = Array.from({ length: 30 }, (_, i) => ({ t: 1_765_000_000 + i * day, o: s.start, h: s.price, l: s.start, c: s.start + (change * i) / 29, v: 1000 }));
  await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: [quote] }));
  await page.route((u) => u.pathname === "/api/finance/chart", (r) => r.fulfill({ json: { ...quote, range: "6mo", points } }));
  await page.route((u) => u.pathname === "/api/finance/search", (r) => r.fulfill({ json: [{ symbol: s.symbol, name: s.name, exchange: "NasdaqGS", type: "EQUITY" }] }));
}

async function openStock(page: Page, s: Stock) {
  await page.evaluate(() => {
    localStorage.setItem("zwork.sidebar.finance", "on");
    localStorage.setItem("zwork.financePrefs", JSON.stringify({ range: "6mo" }));
  });
  await page.reload();
  await page.getByRole("button", { name: "Finance", exact: true }).first().click();
  await page.getByTitle("Find a stock ( / )").click();
  await page.getByRole("textbox", { name: "Go to a stock or ask a question" }).fill(s.symbol);
  await page.getByRole("option").first().click();
  const name = page.getByRole("heading", { name: s.name, level: 1 });
  await expect(name).toBeVisible();
  return name.locator("xpath=ancestor::header[1]");
}

type Box = { x: number; y: number; width: number; height: number };
const apart = (a: Box, b: Box) => a.x + a.width <= b.x + 0.5 || b.x + b.width <= a.x + 0.5 || a.y + a.height <= b.y + 0.5 || b.y + b.height <= a.y + 0.5;
const box = async (l: Locator) => (await l.boundingBox())!;

/** Every text in the header, against every button in it: no two share any space. */
async function expectNoOverlap(header: Locator, s: Stock, page: Page) {
  const texts: [string, Locator][] = [
    ["company name", header.getByRole("heading", { level: 1 })],
    ["ticker", header.getByText(new RegExp(`^${s.symbol} ·`))],
    ["price", header.getByText(/^[\d,]+\.\d\d$/)],
    ["change", header.getByText(/\(\d+\.\d\d%\)/)],
    ["period or date", header.getByText(/^(past 6 months|[A-Z][a-z]{2} \d{1,2}, \d{4})$/)],
  ];
  for (const [what, l] of texts) await expect(l, what).toBeVisible();
  for (const n of ["Watch", "Compare", "Alert"]) {
    const b = await box(header.getByRole("button", { name: new RegExp(`^${n}`) }));
    for (const [what, l] of texts) expect(apart(await box(l), b), `${n} button overlaps the ${what}`).toBe(true);
  }
  // Nothing runs past the header's right edge, and the name is not squeezed to nothing.
  const edge = await box(header);
  for (const [what, l] of texts) {
    const b = await box(l);
    expect(b.x + b.width, `${what} runs past the header`).toBeLessThanOrEqual(edge.x + edge.width + 1);
  }
  expect((await box(header.getByRole("heading", { level: 1 }))).width, "the company name has no room").toBeGreaterThan(60);
  void page;
}

for (const { dark, width, stock } of [
  { dark: false, width: 1280, stock: APPLE },
  { dark: false, width: 1000, stock: APPLE },
  { dark: true, width: 860, stock: APPLE }, // the smallest window the app allows
  { dark: false, width: 720, stock: APPLE }, // below that, to be safe
  { dark: false, width: 860, stock: BERKSHIRE }, // long name, seven-digit price
  { dark: true, width: 1000, stock: BERKSHIRE },
]) {
  test(`the stock header's texts stay clear of its buttons: ${stock.symbol} at ${width}px (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 700 });
    await mockFinance(page, stock);
    await openApp(page, { dark });
    const header = await openStock(page, stock);
    await expectNoOverlap(header, stock, page);
    await shot(page, testInfo, `stock header ${stock.symbol} ${width} ${dark ? "dark" : "light"}`);
  });
}

for (const stock of [APPLE, BERKSHIRE]) {
  test(`scrubbing the chart doesn't make the header jump at 860px (${stock.symbol})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 860, height: 700 });
    await mockFinance(page, stock);
    await openApp(page);
    const header = await openStock(page, stock);
    const chart = page.locator("canvas").first();
    await expect(chart).toBeVisible();
    const cb = await box(chart);
    const heights = new Set<number>();
    const buttonYs = new Set<number>();
    const seen = new Set<string>();
    heights.add(Math.round((await box(header)).height));
    for (let i = 1; i < 20; i++) {
      await page.mouse.move(cb.x + (cb.width * i) / 20, cb.y + cb.height / 2);
      await page.waitForTimeout(40);
      heights.add(Math.round((await box(header)).height));
      buttonYs.add(Math.round((await box(header.getByRole("button", { name: /^Compare/ }))).y));
      seen.add((await header.innerText()).replace(/\s+/g, " "));
      await expectNoOverlap(header, stock, page);
    }
    expect(seen.size, "the header text should change while scrubbing").toBeGreaterThan(1);
    expect([...heights], "the header's height changed while scrubbing").toHaveLength(1);
    expect([...buttonYs], "the buttons moved while scrubbing").toHaveLength(1);
    await shot(page, testInfo, `scrubbing ${stock.symbol}`);
  });
}
