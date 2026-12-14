// Home widgets look like part of zWork (Dec 2026, from the owner's screenshot):
// chat-made widgets repeated the card's title in spaced capitals, indented
// their lists 40px, brought their own fonts and greys, and every card in a row
// stretched to the tallest one. The widgets here are written that old way
// (fixtures/widgets.mjs) and are never regenerated: the house style the page
// route adds has to fix them by itself, in light and dark, wide and narrow.
// The quotes route is mocked: the real one needs the internet.
import type { FrameLocator, Locator, Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

const QUOTES = [
  ["AAPL", "Apple Inc.", 278.03, 1.12],
  ["NVDA", "NVIDIA Corporation", 175.02, -3.27],
  ["TSLA", "Tesla, Inc.", 458.96, 2.7],
  ["SPY", "SPDR S&P 500 ETF Trust", 681.76, -1.09],
  ["MSFT", "Microsoft Corporation", 478.53, -1.02],
].map(([symbol, name, price, changePct]) => ({ symbol, name, price, change: 0, changePct }));

async function makeWidgets(page: Page) {
  const r = await page.request.get(`${backend}/api/widgets`, { headers });
  for (const w of (await r.json()).widgets) await page.request.delete(`${backend}/api/widgets/${w.id}`, { headers });
  await send(page, "[e2e:widgets] put my clock, stocks and habits on Home");
  await expect(page.getByText("Your widgets are on Home.").last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "Home", exact: true }).click();
}

const card = (page: Page, title: string) => page.locator("li", { has: page.locator(`iframe[title="${title}"]`) });
const frame = (page: Page, title: string) => page.frameLocator(`iframe[title="${title}"]`);

/** The colour a CSS colour value paints, as sRGB, by drawing it (color-mix computes to oklab). */
async function painted(l: Locator) {
  return l.evaluate((el) => {
    const c = document.createElement("canvas").getContext("2d")!;
    c.fillStyle = getComputedStyle(el).color;
    c.fillRect(0, 0, 1, 1);
    return [...c.getImageData(0, 0, 1, 1).data.slice(0, 3)];
  });
}
function contrast(a: number[], b: number[]) {
  const lum = (c: number[]) =>
    c.map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}
const token = (page: Page, name: string) =>
  page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(`--${n}`).trim().split(/\s+/).map(Number), name);

async function expectHouseStyle(page: Page, market: FrameLocator) {
  // The repeated title is hidden; the card's own title stays.
  await expect(market.locator("h2")).toBeHidden();
  await expect(frame(page, "Daily Habits").locator("h3")).toBeHidden();
  await expect(card(page, "Market Watch").getByText("Market Watch", { exact: true })).toBeVisible();

  // Rows start where the card's title starts: no browser list indent.
  const title = await card(page, "Market Watch").getByText("Market Watch", { exact: true }).boundingBox();
  const row = await market.locator("li").first().boundingBox();
  expect(Math.abs(row!.x - title!.x), "first stock row lines up with the card title").toBeLessThan(1.5);

  // Cards size to what they hold: the clock is not stretched to the stock list.
  const clock = (await card(page, "Clock & World Times").boundingBox())!;
  const stocks = (await card(page, "Market Watch").boundingBox())!;
  if (Math.abs(clock.y - stocks.y) < 1) expect(clock.height, "clock card keeps its own height").toBeLessThan(stocks.height - 40);

  // Gains and losses read as text on the card (4.5:1), and the app's font is in use.
  const surface = await token(page, "paper-raised");
  for (const cls of [".up", ".down"]) {
    const c = contrast(await painted(market.locator(cls).first()), surface);
    expect(c, `${cls} contrast ${c.toFixed(2)}`).toBeGreaterThanOrEqual(4.5);
  }
  const body = contrast(await painted(market.locator("body")), surface);
  expect(body, "body text contrast").toBeGreaterThanOrEqual(4.5);
  await expect
    .poll(() => market.locator("body").evaluate(() => [...document.fonts].some((f) => f.family.includes("Inter") && f.status === "loaded")))
    .toBe(true);

  // Nothing scrolls sideways inside a card.
  for (const t of ["Clock & World Times", "Market Watch", "Daily Habits"]) {
    const over = await frame(page, t).locator("html").evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(over, `${t} scrolls sideways`).toBeLessThanOrEqual(0);
  }
}

for (const dark of [false, true]) {
  test(`chat-made widgets match zWork on Home (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: QUOTES }));
    await openApp(page, { dark });
    await makeWidgets(page);
    const market = frame(page, "Market Watch");
    await expect(market.locator("li")).toHaveCount(5);
    await frame(page, "Daily Habits").getByText("Read 30 min").click();
    await page.getByRole("heading", { name: /Your widgets/ }).scrollIntoViewIfNeeded();

    for (const width of [1280, 760]) {
      await page.setViewportSize({ width, height: 900 });
      await page.waitForTimeout(400); // frames re-report their height
      await page.getByRole("heading", { name: /Your widgets/ }).evaluate((h) => h.scrollIntoView({ block: "start" }));
      await shot(page, testInfo, `home-widgets-${dark ? "dark" : "light"}-${width}`);
      await expectHouseStyle(page, market);
    }

    // A theme change reaches the widgets without reloading Home.
    await page.evaluate((d) => document.documentElement.classList.replace(d ? "dark" : "light", d ? "light" : "dark"), dark);
    const ink = await token(page, "ink");
    await expect.poll(async () => contrast(await painted(market.locator("body")), ink)).toBeLessThan(1.05);
  });
}
