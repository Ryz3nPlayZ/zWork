// The Usage page: plan gauges, messages over time, this month by model and by
// chat, and own-key spending. The plan numbers come from the zWork account and
// this month's numbers from the local backend; both are faked here so the page
// can be checked for a brand-new account and a very busy one, with long names.
import AxeBuilder from "@axe-core/playwright";
import { mkdirSync } from "node:fs";
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, openSettings, shot } from "./helpers";

const DAY = 86_400_000;
const utcDay = (back: number) => {
  const now = new Date();
  return new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()) - back * DAY).toISOString().slice(0, 10);
};
const localDays = () => {
  const now = new Date();
  return Array.from({ length: now.getDate() }, (_, i) => {
    const d = new Date(now.getFullYear(), now.getMonth(), i + 1);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  });
};
const activity = (days: number, f: (i: number) => number) =>
  Array.from({ length: days }, (_, i) => ({ day: utcDay(days - 1 - i), roots: f(i), continuations: f(i) * 3 }));

const LONG_MODEL = "openrouter/meta-llama/llama-3.3-nemotron-super-49b-instruct-with-a-very-long-preview-suffix-v1.5";
const LONG_CHAT = "Plan the whole three-week family trip to Japan, Korea and Taiwan with trains, hotels, and a daily budget for everyone";

function summary(kind: "heavy" | "empty") {
  const heavy = kind === "heavy";
  return {
    user: { user_id: "e2e-user", email: "e2e@example.invalid", name: "E2E", tier: heavy ? "pro" : "free" },
    router_label: "zWork",
    root_requests_today: heavy ? 214 : 0,
    continuation_requests_today: 0,
    active_runs: 0,
    root_requests_total: heavy ? 48_210 : 0,
    continuation_requests_total: 0,
    five_hour_limit: 100,
    five_hour_used: heavy ? 100 : 0,
    weekly_limit: 100,
    weekly_used: heavy ? 84 : 0,
    refills_at: heavy ? new Date(Date.now() + 2 * 3600_000).toISOString() : null,
    past_week: heavy ? activity(7, (i) => 120 + ((i * 37) % 90)) : [],
    past_month: heavy ? activity(30, (i) => 60 + ((i * 53) % 160)) : [],
    past_year: heavy ? activity(371, (i) => (i % 6 === 0 ? 0 : (i * 31) % 240)) : [],
    free_escalations_left: heavy ? null : 3,
    free_escalations_limit: 3,
    managed_gateway_ready: true,
    managed_gateway_status: "ok",
    billing_enabled: true,
    billing_status: "ok",
    owner_provider_overview: [],
    api_url: "",
  };
}

function month(kind: "heavy" | "empty") {
  const days = localDays();
  const now = days[0].slice(0, 7);
  if (kind === "empty") {
    return { month: now, spent: 0, plan_covered: 0, unpriced: 0, days: days.map((day) => ({ day, spent: 0 })), top_chats: [], by_model: [], limit: 0 };
  }
  return {
    month: now,
    spent: 184.37,
    plan_covered: 12.5,
    unpriced: 3,
    days: days.map((day, i) => ({ day, spent: i % 5 === 3 ? 0 : 2 + ((i * 7.3) % 11) })),
    top_chats: [
      { id: "c1", title: LONG_CHAT, kind: "chat", spent: 61.2, replies: 412 },
      { id: "c2", title: "Morning inbox summary", kind: "automation", spent: 0, replies: 380 },
      { id: "c3", title: "Quarterly sales report", kind: "chat", spent: 44.05, replies: 233 },
      { id: "c4", title: "", kind: "chat", spent: 0.003, replies: 97 },
      { id: "c5", title: "Weekly invoices", kind: "automation", spent: 18, replies: 52 },
    ],
    by_model: [
      { model: "zwork-auto", replies: 1820, cost: 0, spent: 0 },
      { model: "gpt-4.1-mini", replies: 904, cost: 98.2, spent: 98.2 },
      { model: LONG_MODEL, replies: 311, cost: 0, spent: 0 },
      { model: "__claude_code__", replies: 120, cost: 0, spent: 0 },
      { model: "anthropic/claude-sonnet-4.5", replies: 44, cost: 86.17, spent: 86.17 },
    ],
    limit: 200,
  };
}

/**
 * Pretend to be signed in (or not) and serve the given usage, without touching
 * the real account. The browser dev build always has a stand-in user, so
 * "signed out" is the cloud refusing the summary, as it does for a lapsed sign-in.
 */
async function fake(page: Page, opts: { signedIn: boolean; kind: "heavy" | "empty" }) {
  await page.route("https://api.tryzwork.app/api/analytics/summary", (r) =>
    opts.signedIn ? r.fulfill({ json: summary(opts.kind) }) : r.fulfill({ status: 401, json: { error: "signed out" } }),
  );
  await page.route((u) => u.pathname === "/api/usage/month", (r) => r.fulfill({ json: month(opts.kind) }));
  // The limit you set lives in settings; the heavy account has one at $200.
  await page.route((u) => u.pathname === "/api/settings", async (r) => {
    if (r.request().method() !== "GET") return r.continue();
    const res = await r.fetch();
    const json = await res.json();
    await r.fulfill({ status: res.status(), json: { ...json, monthly_limit_usd: opts.kind === "heavy" ? 200 : 0 } });
  });
}

/** The viewport for the report, and the whole page (tall window) for review. */
async function capture(page: Page, testInfo: TestInfo, name: string) {
  await shot(page, testInfo, name);
  const dir = process.env.QA_SHOTS_DIR;
  if (!dir) return;
  mkdirSync(dir, { recursive: true });
  await page.screenshot({ path: `${dir}/${name}.png` });
  const size = page.viewportSize()!;
  await page.setViewportSize({ width: size.width, height: 2200 });
  await page.waitForTimeout(300); // charts re-measure
  await page.screenshot({ path: `${dir}/${name}-full.png` });
  await page.setViewportSize(size);
}

async function openUsage(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: /^Usage & plan/ }).click();
  await expect(page.locator("[data-e2e-spend]")).toBeVisible();
}

/** Nothing on the page may push it wider than the window (long names truncate instead). */
async function expectNoSideScroll(page: Page) {
  const wide = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>("[data-e2e-usage], [data-e2e-usage] *")]
      .filter((el) => el.scrollWidth > el.clientWidth + 1 && ["auto", "scroll"].includes(getComputedStyle(el).overflowX))
      .map((el) => el.className.toString().slice(0, 80)),
  );
  expect(wide, "something scrolls sideways").toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
}

async function axe(page: Page) {
  const scan = await new AxeBuilder({ page }).include("[data-e2e-usage]").withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
  expect(scan.violations.map((v) => `${v.id}: ${v.nodes.map((n) => `${n.target.join(" ")} ${n.failureSummary}`).join(" | ")}`)).toEqual([]);
}

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 860, height: 560 } },
]) {
  const theme = dark ? "dark" : "light";
  const label = `${theme}, ${size.width}x${size.height}`;

  test(`usage page, a busy account with long names (${label})`, async ({ page }, testInfo) => {
    test.setTimeout(90_000);
    await fake(page, { signedIn: true, kind: "heavy" });
    await page.setViewportSize(size);
    await openApp(page, { dark });
    await openUsage(page);

    // Plan: both gauges, their status in words, and when work can start again.
    const week = page.getByRole("meter", { name: /This week/ });
    await expect(week).toHaveAttribute("aria-valuenow", "84");
    await expect(week.getByText("Almost used up")).toBeVisible();
    await expect(page.getByRole("meter", { name: /Right now/ }).getByText("Used up")).toBeVisible();
    await expect(page.getByText(/New tasks can start again/)).toBeVisible();
    await expect(page.getByRole("button", { name: "Manage plan" })).toBeVisible();

    // Messages over time, switchable to 30 days.
    await expect(page.getByRole("group", { name: "Messages per day, last 7 days" })).toBeVisible();
    await page.getByRole("tab", { name: "30 days" }).click();
    await expect(page.getByRole("group", { name: "Messages per day, last 30 days" })).toBeVisible();

    // This month, by model (names people know, long ones cut short) and by chat.
    const models = page.getByRole("list", { name: "Replies by model" });
    await expect(models.getByText("Claude Code")).toBeVisible();
    await expect(models.getByText("claude-sonnet-4.5")).toBeVisible();
    const long = models.getByTitle(/nemotron/);
    await expect(long).toBeVisible();
    expect(await long.evaluate((el) => el.scrollWidth > el.clientWidth), "the long model name is truncated").toBe(true);
    const chats = page.getByRole("list", { name: "Replies by chat and scheduled task" });
    await expect(chats.getByRole("listitem")).toHaveCount(5);
    await expect(chats.getByText("Untitled chat")).toBeVisible();
    await expect(chats.locator('[aria-label="Scheduled task"]')).toHaveCount(2);

    // Own keys: total against the limit, the chart, and the unpriced note.
    const spend = page.locator("[data-e2e-spend]");
    await expect(spend.getByTestId("spend-total")).toHaveText("$184.37");
    await expect(spend.getByText("of your $200 limit")).toBeVisible();
    await expect(spend.getByText("Almost at your limit")).toBeVisible();
    await expect(spend.getByRole("group", { name: "Spending per day this month" })).toBeVisible();
    await expect(spend.getByText(/3 replies used a model with no published price/)).toBeVisible();
    await expect(page.getByText(/tokens|API calls/i)).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Past year" })).toBeVisible();

    await expectNoSideScroll(page);
    await axe(page);
    await capture(page, testInfo, `usage-busy-${theme}-${size.width}x${size.height}`);

    // A chat row opens that chat.
    await chats.getByRole("button", { name: /Quarterly sales report/ }).click();
    await expect(page.locator("[data-e2e-spend]")).toHaveCount(0);
  });

  test(`usage page, a brand-new account (${label})`, async ({ page }, testInfo) => {
    test.setTimeout(60_000);
    await fake(page, { signedIn: true, kind: "empty" });
    await page.setViewportSize(size);
    await openApp(page, { dark });
    await openUsage(page);

    await expect(page.getByRole("meter", { name: /This week/ })).toHaveAttribute("aria-valuenow", "0");
    await expect(page.getByRole("button", { name: "Upgrade" })).toBeVisible();
    await expect(page.getByText(/Hard tasks: 3 more go to the stronger model/)).toBeVisible();
    await expect(page.getByText("No messages in these 7 days.")).toBeVisible();
    await expect(page.getByText(/No replies yet this month/)).toBeVisible();
    await expect(page.getByTestId("spend-total")).toHaveText("$0");
    await expect(page.getByText("Nothing billed to your own keys yet this month.")).toBeVisible();
    await expect(page.getByText("Off", { exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Past year" })).toHaveCount(0);

    await expectNoSideScroll(page);
    await axe(page);
    await capture(page, testInfo, `usage-new-${theme}-${size.width}x${size.height}`);
  });
}

test("usage page while signed out still shows this month", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await fake(page, { signedIn: false, kind: "heavy" });
  await page.setViewportSize({ width: 860, height: 560 });
  await openApp(page);
  await openUsage(page);
  await expect(page.getByRole("button", { name: "Sign in with Google" })).toBeVisible();
  await expect(page.getByRole("list", { name: "Replies by model" })).toBeVisible();
  await expect(page.getByRole("meter")).toHaveCount(0);
  await axe(page);
  await capture(page, testInfo, "usage-signed-out-light-860x560");
});
