// Home is a dashboard (Dec 2026, THE-207): blocks on a snapping grid that the
// user drags, resizes, hides and brings back, with the layout kept across
// reloads. A pointer is not required: the grip button moves and resizes with
// the arrow keys. "This week" shows scheduled runs and saved meetings, and
// "Plan my week" opens a chat that already holds the week. Light and dark, a
// short narrow window, a new user with no widgets, and a full page.
//
// Home leads with an ink "Today" card (the next meeting, three counts, a box
// to ask zWork), a week chart and a heatmap of chats. "Add to Home" under a
// reply asks for a widget, which the model writes as a spec in zWork's own
// widget library and Home draws with its own components.
//
// The clock is pinned to 10:00 today: the seeded meetings sit later in the day,
// so the card and the week read the same at any hour (with the real clock the
// 23:00 meeting had already started when the suite ran late in the evening).
// QA_SHOTS=<folder> keeps 2x copies of the screenshots for the owner's review.
import { mkdirSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Locator, Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

const NOW = (() => {
  const d = new Date();
  d.setHours(10, 0, 0, 0);
  return d.getTime();
})();

/**
 * Pins the page's clock, and the backend's idea of "now" that Home reads, to 10:00 today.
 * Scheduled jobs count as created then too: the week block drops runs from before a job
 * existed, so one really created on a Sunday after 23:30 had no run left this week.
 */
async function pinClock(page: Page) {
  await page.clock.setSystemTime(NOW);
  await page.route(
    (u) => u.pathname === "/api/schedules",
    async (route) => {
      if (route.request().method() !== "GET") return route.continue();
      const res = await route.fetch();
      const { tasks } = (await res.json()) as { tasks: object[] };
      await route.fulfill({ response: res, json: { tasks: tasks.map((t) => ({ ...t, created_at: NOW })) } });
    },
  );
  await page.route(
    (u) => u.pathname === "/api/today",
    async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, json: { ...(await res.json()), now_ms: NOW } });
    },
  );
}

/** Also keeps a 2x copy for the owner's review when QA_SHOTS names a folder. */
async function keep(page: Page, testInfo: TestInfo, name: string) {
  await shot(page, testInfo, name);
  const dir = process.env.QA_SHOTS;
  if (dir) {
    mkdirSync(dir, { recursive: true });
    await page.screenshot({ path: `${dir}/${name}.png` });
  }
}

test.use({ deviceScaleFactor: process.env.QA_SHOTS ? 2 : 1 });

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

async function clearWeek(request: APIRequestContext) {
  const { tasks } = await (await request.get(`${backend}/api/schedules`, { headers })).json();
  for (const t of tasks) await request.delete(`${backend}/api/schedules/${t.id}`, { headers });
  const { events } = await (await request.get(`${backend}/api/events`, { headers })).json();
  for (const e of events) await request.delete(`${backend}/api/events/${e.id}`, { headers });
}

async function seedWeek(request: APIRequestContext) {
  await clearWeek(request);
  await request.post(`${backend}/api/schedules`, {
    headers,
    // Every day, later than the pinned 10:00 (see pinClock), so today always has a run to show.
    data: { title: "Evening email summary", prompt: "List the emails that need a reply.", daily_time: "23:30", daily_weekdays: [0, 1, 2, 3, 4, 5, 6] },
  });
  const d = new Date(NOW);
  const date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  await request.post(`${backend}/api/events`, { headers, data: { title: "Team standup", date, start_time: "15:00", end_time: "15:30" } });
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

/** Where an element sits once it has stopped moving (widget frames settle their height after load). */
async function stillBox(el: Locator) {
  let last = "";
  for (let i = 0; i < 20; i++) {
    const box = (await el.boundingBox())!;
    const now = JSON.stringify(box);
    if (now === last) return box;
    last = now;
    await el.page().waitForTimeout(100);
  }
  return (await el.boundingBox())!;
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

/** Fails if Home scrolls sideways (something too wide for the window). */
async function expectNoSideways(page: Page, what: string) {
  const { over, culprit } = await page.locator("section[data-block]").first().evaluate((el) => {
    const scroller = el.closest(".overflow-y-auto")!;
    const edge = scroller.getBoundingClientRect().right;
    // The innermost element that pokes out, so a failure names it.
    const out = [...scroller.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > edge + 0.5);
    const last = out.at(-1);
    return {
      over: scroller.scrollWidth - scroller.clientWidth,
      culprit: last ? `${last.tagName.toLowerCase()}.${String(last.getAttribute("class")).slice(0, 80)} "${(last.textContent ?? "").slice(0, 40)}"` : "",
    };
  });
  expect(over, `${what}: Home scrolls sideways (${culprit})`).toBeLessThanOrEqual(0);
}

test.describe.configure({ mode: "serial" });

// The app refetches schedules when a reply ends, which is also where some tests end: a pinClock route
// still answering as the page closes must not fail the test.
test.afterEach(({ page }) => page.unrouteAll({ behavior: "ignoreErrors" }));

test("a new user gets a starter block, and templates open a prefilled chat", async ({ page, request }, testInfo) => {
  await pinClock(page);
  await clearWidgets(request);
  await clearWeek(request);
  await openApp(page);
  await home(page);
  // Nothing at all yet: the lead card says so instead of showing zeros alone.
  const today = block(page, "Today");
  await expect(today).toContainText("Nothing scheduled");
  await expect(today).toContainText(/0\s*meetings left/);
  await expect(block(page, "Your chats")).toBeVisible();
  await keep(page, testInfo, "home-empty-light");
  await scan(page, "Home empty");

  await seedWeek(request);
  await page.reload();
  await home(page);
  const starter = block(page, "Add a widget");
  await expect(starter).toBeVisible();
  await expect(block(page, "This week")).toContainText("Evening email summary");
  await expect(block(page, "This week")).toContainText("Dentist");

  await starter.getByRole("button", { name: "World clock" }).click();
  await expect(composer(page)).toHaveValue(/Make a widget for my Home page/);
});

for (const dark of [false, true]) {
  test(`blocks move, resize, hide and stay put after a reload (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await pinClock(page);
    await page.route((u) => u.pathname === "/api/finance/quotes", (r) => r.fulfill({ json: QUOTES }));
    await clearWidgets(request);
    await seedWeek(request);
    await openApp(page, { dark });
    await makeWidgets(page);
    await expect(block(page, "Add a widget")).toHaveCount(0);
    await page.waitForTimeout(400); // frames report their height
    await keep(page, testInfo, `home-${dark ? "dark" : "light"}-1280`);
    await scan(page, `Home ${dark ? "dark" : "light"}`);

    // Drag a widget's header onto the first block: it takes that place.
    const before = await order(page);
    const habits = block(page, "Daily Habits");
    await habits.scrollIntoViewIfNeeded();
    const from = await stillBox(habits.locator("h2"));
    await page.mouse.move(from.x + 10, from.y + from.height / 2);
    await page.mouse.down();
    const first = block(page, before[0]!);
    await first.scrollIntoViewIfNeeded();
    const to = await stillBox(first.locator("h2"));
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
  await pinClock(page);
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
    await keep(page, testInfo, `home-narrow-dark-${width}x${height}`);
    await expectNoSideways(page, `${width}x${height}`);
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


for (const dark of [false, true]) {
  test(`Home leads with today, the week as a chart and chats as a heatmap (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await pinClock(page);
    await clearWidgets(request);
    await seedWeek(request);
    await openApp(page, { dark });
    await home(page);

    // The lead card: the next meeting with how long until it, and the counts.
    const today = block(page, "Today");
    await expect(today).toContainText("Next up, in 5 h");
    await expect(today).toContainText(/3:00\s?PM|15:00/);
    await expect(today).toContainText("Team standup");
    await expect(today).toContainText(/2\s*meetings left/);
    const pulse = block(page, "Week at a glance");
    await expect(pulse.locator("table caption")).toHaveText("Meetings and jobs each day");
    const chats = block(page, "Your chats");
    await expect(chats.getByRole("img", { name: /^Chats started each day/ })).toHaveAttribute("aria-label", /over the last 13 weeks/);
    await keep(page, testInfo, `home-hero-${dark ? "dark" : "light"}`);
    await scan(page, `Home hero ${dark ? "dark" : "light"}`);

    // The pills switch what the chart shows.
    await pulse.getByRole("tab", { name: "Next" }).click();
    await expect(pulse.getByRole("tab", { name: "Next" })).toHaveAttribute("aria-selected", "true");
    await chats.getByRole("tab", { name: "6 mo" }).click();
    await expect(chats.getByRole("img", { name: /^Chats started each day/ })).toHaveAttribute("aria-label", /over the last 26 weeks/);

    // Short windows: nothing sideways, and the lead card still fits.
    for (const [width, height] of [
      [1100, 560],
      [860, 640],
    ]) {
      await page.setViewportSize({ width, height });
      await page.waitForTimeout(300);
      await expectNoSideways(page, `${width}x${height}`);
      const card = (await today.boundingBox())!;
      expect(card.x + card.width, `Today card fits at ${width}px`).toBeLessThanOrEqual(width);
      await keep(page, testInfo, `home-hero-${dark ? "dark" : "light"}-${width}x${height}`);
    }

    // Asking from Home starts a chat with the question already sent.
    await today.getByRole("textbox", { name: "Ask zWork" }).fill("What is left for today?");
    await today.getByRole("button", { name: "Ask", exact: true }).click();
    await expect(page.getByText("What is left for today?").last()).toBeVisible();
    await waitForTurnEnd(page);
  });
}

for (const dark of [false, true]) {
  test(`Add to Home turns a reply into a widget Home draws itself (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await pinClock(page);
    await clearWidgets(request);
    await seedWeek(request);
    await openApp(page, { dark });
    await send(page, "How far am I with my reading?");
    await waitForTurnEnd(page);

    // Only the last reply offers it, and not once the widget is made.
    const add = page.getByRole("button", { name: "Add to Home" });
    await expect(add).toHaveCount(1);
    await add.click();
    await expect(page.getByText("Your widgets are on Home.").last()).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await expect(page.getByRole("button", { name: "Add to Home" })).toHaveCount(0);

    await home(page);
    const title = "Reading list for the quarterly planning offsite with the whole regional team";
    const widget = block(page, title);
    await expect(widget).toBeVisible();
    const spec = widget.locator("[data-spec-widget]");
    await expect(spec).toContainText("Pages read");
    await expect(spec).toContainText("1,240");
    await expect(spec).toContainText("An unusually long book title");
    await expect(spec.getByText("Goal", { exact: true }).first()).toBeVisible(); // legend: two series
    await expect(spec.locator("table")).toHaveCount(1); // the chart's numbers for screen readers
    await widget.scrollIntoViewIfNeeded();
    // Long titles and items wrap or clip inside the card instead of spilling out.
    const spill = await widget.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(spill, "widget content spills sideways").toBeLessThanOrEqual(0);
    await keep(page, testInfo, `home-spec-widget-${dark ? "dark" : "light"}`);
    await scan(page, `Home spec widget ${dark ? "dark" : "light"}`);

    for (const [width, height] of [
      [1100, 560],
      [860, 640],
    ]) {
      await page.setViewportSize({ width, height });
      await page.waitForTimeout(300);
      await expectNoSideways(page, `${width}x${height} with a spec widget`);
      await widget.scrollIntoViewIfNeeded();
      await keep(page, testInfo, `home-spec-widget-${dark ? "dark" : "light"}-${width}x${height}`);
    }

    // A button in the widget asks zWork.
    await spec.getByRole("button", { name: "Suggest the next book" }).click();
    await expect(page.getByText("Suggest the next book for my reading list").last()).toBeVisible();
    await waitForTurnEnd(page);

    // The pencil opens a chat to change it.
    await home(page);
    await block(page, title).getByRole("button", { name: `Change ${title}` }).click();
    await expect(composer(page)).toHaveValue(/^Change my "Reading list for the quarterly/);
  });
}
