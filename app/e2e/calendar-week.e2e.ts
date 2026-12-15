// Scheduled → Week: a read-only week calendar of when each scheduled task
// runs, plus meetings saved in zWork. Recurring tasks are spread over their
// days, a click opens the task's editor, and the week turns into a list of
// days in a narrow window. Light and dark, with an accessibility scan.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

/** Removes every scheduled task and saved event, so the week starts empty. */
async function clear(request: APIRequestContext) {
  const { tasks } = await (await request.get(`${backend}/api/schedules`, { headers })).json();
  for (const t of tasks) await request.delete(`${backend}/api/schedules/${t.id}`, { headers });
  const { events } = await (await request.get(`${backend}/api/events`, { headers })).json();
  for (const e of events) await request.delete(`${backend}/api/events/${e.id}`, { headers });
}

async function seed(request: APIRequestContext) {
  // The backend answers 200 with { error } on a refusal, so check the body.
  const add = async (data: Record<string, unknown>) =>
    expect((await (await request.post(`${backend}/api/schedules`, { headers, data })).json()).error, `create ${data.title}`).toBeUndefined();
  await add({ title: "Morning email summary", prompt: "List the emails that need a reply.", daily_time: "08:00", daily_weekdays: [1, 2, 3, 4, 5] });
  await add({
    title: "Bills and receipts, with a name long enough that it has to wrap onto a second line in a narrow column",
    prompt: "Make a table of bills due this week.",
    daily_time: "09:30",
    daily_weekdays: [1, 3, 5],
  });
  await add({ title: "Check the Lisbon flight price", prompt: "Tell me if it drops.", interval_minutes: 120 });
  // Email-triggered jobs depend on a build flag; week.test.ts covers leaving them out.
  await add({ title: "Paused one", prompt: "x", daily_time: "07:00", enabled: false });
  // A meeting next Tuesday, saved in zWork.
  const now = new Date();
  const nextMonday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - ((now.getDay() + 6) % 7) + 7);
  const tue = new Date(nextMonday.getFullYear(), nextMonday.getMonth(), nextMonday.getDate() + 1);
  const date = `${tue.getFullYear()}-${String(tue.getMonth() + 1).padStart(2, "0")}-${String(tue.getDate()).padStart(2, "0")}`;
  await request.post(`${backend}/api/events`, { headers, data: { title: "Dentist", date, start_time: "10:00", end_time: "10:30" } });
}

async function openWeek(page: Page) {
  await page.getByRole("button", { name: "Scheduled", exact: true }).first().click();
  await page.getByRole("tab", { name: "Week" }).click();
}

async function scan(page: Page, what: string) {
  const r = await new AxeBuilder({ page })
    .include('[aria-label="Week calendar"]')
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.length}`), `${what}: accessibility`).toEqual([]);
}

test.describe.configure({ mode: "serial" });

test("with nothing scheduled, the week says how to make a task", async ({ page, request }, testInfo) => {
  await clear(request);
  await openApp(page, { waitForModel: false });
  await openWeek(page);
  await expect(page.getByText("Nothing on your calendar yet")).toBeVisible();
  await expect(page.getByText("Ask zWork in a chat", { exact: false })).toBeVisible();
  await shot(page, testInfo, "week-empty-light");
  await page.getByRole("button", { name: "Start a chat" }).click();
  await expect(page.getByText("Nothing on your calendar yet")).toHaveCount(0);
  await expect(composer(page)).toBeVisible();
});

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 1280, height: 800 } },
  { dark: false, size: { width: 860, height: 640 } },
  { dark: true, size: { width: 860, height: 640 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`the week shows scheduled runs and meetings (${label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(60_000);
    await clear(request);
    await seed(request);
    await page.setViewportSize(size);
    await openApp(page, { dark, waitForModel: false });
    await openWeek(page);

    const week = page.getByRole("region", { name: "Week calendar" });
    await expect(week).toBeVisible();
    const today = week.locator('section[aria-current="date"]');
    await expect(today).toHaveCount(1);
    await expect(week.getByRole("button", { name: "Today", exact: true })).toBeDisabled();
    await expect(week.getByText("1 paused task isn't shown.")).toBeVisible();
    await expect(page.getByText("Paused one")).toHaveCount(0);
    // No sideways scroll at any width.
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await shot(page, testInfo, `week-this-${dark ? "dark" : "light"}-${size.width}`);

    // Next week is all in the future, so every recurring run is there.
    await week.getByRole("button", { name: "Next week" }).click();
    await expect(week.locator('section[aria-current="date"]')).toHaveCount(0);
    await expect(week.getByRole("button", { name: "Today", exact: true })).toBeEnabled();
    const days = week.locator("section");
    await expect(days).toHaveCount(7);
    const counts = async (title: string) => {
      const out: number[] = [];
      for (let i = 0; i < 7; i++) out.push(await days.nth(i).getByRole("button", { name: title }).count());
      return out;
    };
    expect(await counts("Morning email summary")).toEqual([1, 1, 1, 1, 1, 0, 0]);
    expect(await counts("Bills and receipts")).toEqual([1, 0, 1, 0, 1, 0, 0]);
    expect(await counts("Check the Lisbon flight price")).toEqual([1, 1, 1, 1, 1, 1, 1]);
    await expect(days.nth(0).getByText("Every 2 hours")).toBeVisible();
    await expect(days.nth(1).getByText("Dentist")).toBeVisible();
    await expect(days.nth(1).getByRole("img", { name: "Meeting" })).toBeVisible();

    const wide = size.width >= 1200;
    const firstBox = (await days.nth(0).boundingBox())!;
    const secondBox = (await days.nth(1).boundingBox())!;
    if (wide) expect(secondBox.x, "days side by side").toBeGreaterThan(firstBox.x);
    else expect(secondBox.y, "days stacked in a narrow window").toBeGreaterThan(firstBox.y);
    await expectInsideViewport(page, week.getByRole("button", { name: "Next week" }), "Next week button");
    await shot(page, testInfo, `week-next-${dark ? "dark" : "light"}-${size.width}`);
    await scan(page, label);

    // A click opens the task's editor.
    await days.nth(2).getByRole("button", { name: "Morning email summary" }).click();
    const edit = page.getByRole("dialog", { name: "Edit scheduled task" });
    await expect(edit).toBeVisible();
    await expect(edit.getByLabel("Task name")).toHaveValue("Morning email summary");
    await page.keyboard.press("Escape");
    await expect(edit).toHaveCount(0);

    // Back to this week; the list view still works.
    await week.getByRole("button", { name: "Previous week" }).click();
    await expect(week.locator('section[aria-current="date"]')).toHaveCount(1);
    await page.getByRole("tab", { name: "List" }).click();
    await expect(page.getByText("Your tasks")).toBeVisible();
    await clear(request);
  });
}
