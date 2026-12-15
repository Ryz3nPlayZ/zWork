// Home is a dashboard (Dec 2026, THE-207): blocks on a snapping grid that the
// user drags, resizes, hides and brings back, with the layout kept across
// reloads. A pointer is not required: the grip button moves and resizes with
// the arrow keys. "This week" shows scheduled runs and saved meetings, and
// "Plan my week" opens a chat that already holds the week. Light and dark, a
// short narrow window, a new user with no widgets, and a full page.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

const QUOTES = [
  ["AAPL", "Apple Inc.", 278.03, 1.12],
  ["NVDA", "NVIDIA Corporation", 175.02, -3.27],
  ["MSFT", "Microsoft Corporation", 478.53, -1.02],
].map(([symbol, name, price, changePct]) => ({ symbol, name, price, change: 0, changePct }));

async function clearWidgets(request: APIRequestContext) {
  const { widgets } = await (await request.get(`${backend}/api/widgets`, { headers })).json();
  for (const w of widgets) await request.delete(`${backend}/api/widgets/${w.id}`, { headers });
}

async function seedWeek(request: APIRequestContext) {
  const { tasks } = await (await request.get(`${backend}/api/schedules`, { headers })).json();
  for (const t of tasks) await request.delete(`${backend}/api/schedules/${t.id}`, { headers });
  const { events } = await (await request.get(`${backend}/api/events`, { headers })).json();
  for (const e of events) await request.delete(`${backend}/api/events/${e.id}`, { headers });
  await request.post(`${backend}/api/schedules`, {
    headers,
    data: { title: "Morning email summary", prompt: "List the emails that need a reply.", daily_time: "08:00", daily_weekdays: [1, 2, 3, 4, 5] },
  });
  const d = new Date();
  const date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  await request.post(`${backend}/api/events`, { headers, data: { title: "Dentist", date, start_time: "23:00", end_time: "23:30" } });
}

const home = (page: Page) => page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "Home", exact: true }).click();
const block = (page: Page, name: string) => page.locator(`section[data-block][aria-label="${name}"]`);
const order = (page: Page) => page.locator("section[data-block]").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label")));

async function makeWidgets(page: Page) {
  await send(page, "[e2e:widgets] put my clock, stocks and habits on Home");
  await expect(page.getByText("Your widgets are on Home.").last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await home(page);
  await expect(block(page, "Market Watch")).toBeVisible();
}

async function scan(page: Page, what: string) {
  const r = await new AxeBuilder({ page })
    .include("[data-block]")
    // Widget pages are chat-made; widgets.e2e.ts checks the colours zWork gives them.
    .exclude("iframe")
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ") + " :: " + n.any.map((a) => a.message).join("; ")).join("\n")}`), `${what}: accessibility`).toEqual([]);
}

test.describe.configure({ mode: "serial" });

test("a new user gets a starter block, and templates open a prefilled chat", async ({ page, request }, testInfo) => {
  await clearWidgets(request);
  await seedWeek(request);
  await openApp(page);
  await home(page);
  const starter = block(page, "Add a widget");
  await expect(starter).toBeVisible();
  await expect(block(page, "This week")).toContainText("Morning email summary");
  await expect(block(page, "This week")).toContainText("Dentist");
  await shot(page, testInfo, "home-empty-light");

  await starter.getByRole("button", { name: "World clock" }).click();
  await expect(composer(page)).toHaveValue(/Make a widget for my Home page/);
});

for (const dark of [false, true]) {
  test(`blocks move, resize, hide and stay put after a reload (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: QUOTES }));
    await clearWidgets(request);
    await seedWeek(request);
    await openApp(page, { dark });
      await makeWidgets(page);
    await expect(block(page, "Add a widget")).toHaveCount(0);
    await page.waitForTimeout(400); // frames report their height
    await shot(page, testInfo, `home-${dark ? "dark" : "light"}-1280`);
    await scan(page, `Home ${dark ? "dark" : "light"}`);

    // Drag a widget's header onto the first block: it takes that place.
    const before = await order(page);
    const habits = block(page, "Daily Habits");
    await habits.scrollIntoViewIfNeeded();
    const from = (await habits.locator("h2").boundingBox())!;
    await page.mouse.move(from.x + 10, from.y + from.height / 2);
    await page.mouse.down();
    const first = block(page, before[0]!);
    await first.scrollIntoViewIfNeeded();
    const to = (await first.locator("h2").boundingBox())!;
    await page.mouse.move(to.x + 20, to.y + to.height / 2, { steps: 12 });
    await page.mouse.up();
    await expect.poll(() => order(page)).toEqual(["Daily Habits", ...before.filter((t) => t !== "Daily Habits")]);

    // The grip moves it back with the keyboard and keeps focus.
    const grip = habits.getByRole("button", { name: "Move or resize Daily Habits" });
    await grip.focus();
    await page.keyboard.press("ArrowRight");
    await expect.poll(async () => (await order(page)).indexOf("Daily Habits")).toBe(1);
    await expect(grip).toBeFocused();

    // Shift+Right widens it by a column; Shift+Down sets a height.
    const w0 = (await habits.boundingBox())!.width;
    await page.keyboard.press("Shift+ArrowRight");
    await expect.poll(async () => (await habits.boundingBox())!.width).toBeGreaterThan(w0 + 50);
    await page.keyboard.press("Shift+ArrowDown");
    const h1 = (await habits.boundingBox())!.height;

    // The corner drag resizes too, snapping to rows.
    await habits.hover();
    const box = (await habits.boundingBox())!;
    await page.mouse.move(box.x + box.width - 6, box.y + box.height - 6);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width - 6, box.y + box.height + 110, { steps: 8 });
    await page.mouse.up();
    await expect.poll(async () => (await habits.boundingBox())!.height).toBeGreaterThan(h1 + 80);

    // "Fit to content" is offered once a height is set.
    await habits.getByRole("button", { name: "Daily Habits options" }).click();
    await expect(page.getByRole("menuitem", { name: "Fit to content" })).toBeVisible();
    await page.keyboard.press("Escape");

    // Hide "This week", then bring it back from Add to Home.
    await block(page, "This week").getByRole("button", { name: "This week options" }).click();
    await page.getByRole("menuitem", { name: "Hide from Home" }).click();
    await expect(block(page, "This week")).toHaveCount(0);

    // The layout survives a reload.
    const kept = await order(page);
    const keptWidth = (await habits.boundingBox())!.width;
    await page.reload();
    await home(page);
    await expect(block(page, "Daily Habits")).toBeVisible();
    await expect.poll(() => order(page)).toEqual(kept);
    expect(Math.abs((await habits.boundingBox())!.width - keptWidth)).toBeLessThan(2);

    const add = page.getByRole("button", { name: "Add to Home" });
    await add.click();
    const menu = page.getByRole("menu");
    await expectInsideViewport(page, menu, "Add to Home menu");
    await page.getByRole("menuitem", { name: "Show this week" }).click();
    await expect(block(page, "This week")).toBeVisible();

    // Removing a widget asks first.
    await block(page, "Clock & World Times").getByRole("button", { name: "Clock & World Times options" }).click();
    await page.getByRole("menuitem", { name: "Remove widget" }).click();
    const dialog = page.getByRole("alertdialog");
    await expect(dialog).toContainText("Remove “Clock & World Times”?");
    await shot(page, testInfo, `home-remove-confirm-${dark ? "dark" : "light"}`);
    await dialog.getByRole("button", { name: "Remove" }).click();
    await expect(block(page, "Clock & World Times")).toHaveCount(0);
  });
}

test("a short narrow window stacks blocks and keeps menus on screen", async ({ page, request }, testInfo) => {
  await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: QUOTES }));
  await clearWidgets(request);
  await seedWeek(request);
  await openApp(page, { dark: true });
  await makeWidgets(page);
  // A full page: three more widgets.
  await page.getByRole("button", { name: /^New chat/ }).first().click();
  await send(page, "[e2e:widgets] again");
  await expect(page.getByText("Your widgets are on Home.").last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await home(page);

  for (const [width, height] of [
    [760, 560],
    [560, 520],
  ]) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(400);
    await shot(page, testInfo, `home-narrow-dark-${width}x${height}`);
    // Nothing on Home scrolls sideways.
    const over = await page.locator("section[data-block]").first().evaluate((el) => {
      const scroller = el.closest(".overflow-y-auto")!;
      return scroller.scrollWidth - scroller.clientWidth;
    });
    expect(over, `Home scrolls sideways at ${width}px`).toBeLessThanOrEqual(0);
  }

  // A menu opened near the bottom of the window flips up and stays on screen.
  const last = page.locator("section[data-block]").last();
  await last.scrollIntoViewIfNeeded();
  await last.locator("button[aria-label$=' options']").click();
  await expectInsideViewport(page, page.getByRole("menu"), "block menu near the bottom");
  await shot(page, testInfo, "home-menu-bottom-dark");
  await page.keyboard.press("Escape");

  // Plan my week opens a chat that already lists the week.
  await block(page, "This week").scrollIntoViewIfNeeded();
  await block(page, "This week").getByRole("button", { name: "Plan my week" }).click();
  await expect(composer(page)).toHaveValue(/Help me plan/);
});
