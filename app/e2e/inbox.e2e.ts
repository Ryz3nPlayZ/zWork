// The Inbox is zWork writing to you. It must stay readable when a scheduled
// task posted the same notice hundreds of times (the "This week 228" flood),
// show which step waits for an OK, keep long results short until asked, and
// work in light, dark and a short window.
import { mkdirSync } from "node:fs";
import { expect, test } from "./test";
import type { Page, TestInfo } from "@playwright/test";
import type { InboxItem, ScheduledTask } from "../src/lib/api";
import { openApp, shot } from "./helpers";

const HOUR = 3_600_000;
// A fixed mid-afternoon "now", so items from a few hours ago are always
// "Today" (with the real clock this test failed every night after midnight).
const NOW = new Date(2026, 5, 17, 15, 0).getTime();
const MAIL_TASK = "e2e-task-mail";
const PRICE_TASK = "e2e-task-price";

function seed(chatId = "e2e-chat-1", now = Date.now()): InboxItem[] {
  const base = { chat_id: null, read: false } as const;
  const flood: InboxItem[] = Array.from({ length: 300 }, (_, i) => ({
    ...base,
    id: `late-${i}`,
    task_id: MAIL_TASK,
    kind: "flag",
    title: "“Check my emails every monday morning” ran late",
    body: `It was due Monday at 9:00 AM but zWork wasn't open. It ran on day ${i + 1}.`,
    created_at: now - 3 * 24 * HOUR - i * 60_000,
  }));
  return [
    {
      ...base,
      id: "ok-1",
      task_id: MAIL_TASK,
      chat_id: chatId,
      kind: "approval",
      title: "Send the weekly summary to team@acme.example",
      body: "Gmail, to 12 people. The draft is in the conversation.",
      created_at: now - 20 * 60_000,
      pending_action: { tool: "GMAIL_SEND_EMAIL", params: {} },
    },
    {
      ...base,
      id: "ok-2",
      task_id: PRICE_TASK,
      chat_id: chatId,
      kind: "flag",
      title: "Needs your OK: Save the fare table to Documents/lisbon-fares.xlsx",
      body: "A scheduled job stopped before this step because nobody was there to say yes:\n\n**Save the fare table to Documents/lisbon-fares.xlsx**",
      created_at: now - 40 * 60_000,
    },
    {
      ...base,
      id: "res-1",
      task_id: MAIL_TASK,
      chat_id: "e2e-chat-2",
      kind: "summary",
      title: "3 emails need a reply, one is from your landlord",
      body: "Found: • **Landlord**: the boiler visit moved to Thursday 10:00, reply to confirm • Itoya: order shipped, arrives Friday • GitHub: 2 pull requests waiting for review • Newsletter digest: nothing important • Bank: statement ready • Dentist: reminder for the 18th • School: trip form due Monday",
      created_at: now - 2 * HOUR,
    },
    {
      ...base,
      id: "res-2",
      task_id: PRICE_TASK,
      kind: "summary",
      title: "The Lisbon flight dropped to €365",
      body: "- Was €412 yesterday\n- Same seat, same times",
      created_at: now - 3 * HOUR,
      read: true,
    },
    {
      ...base,
      id: "err-1",
      task_id: PRICE_TASK,
      kind: "error",
      title: "Couldn't open the airline's page",
      body: "The site asked for a sign-in. Open the conversation to see where it stopped.",
      created_at: now - 26 * HOUR,
      read: true,
    },
    ...flood,
  ];
}

/** Serves a fake inbox from memory, the way the backend does, and records what the page asked for. */
async function fakeInbox(page: Page, items: InboxItem[]) {
  const calls: string[] = [];
  const reply = () => ({ items, unread_count: items.filter((i) => !i.read).length });
  await page.route(/\/api\/inbox(\/.*)?(\?.*)?$/, async (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    calls.push(`${req.method()} ${path}`);
    if (req.method() === "GET") return route.fulfill({ json: reply() });
    if (path.endsWith("/all-read")) items.forEach((i) => (i.read = true));
    else if (path.endsWith("/done")) {
      const { ids, done } = req.postDataJSON() as { ids: string[]; done: boolean };
      for (const i of items.filter((i) => ids.includes(i.id))) {
        i.done_at = done ? Date.now() : undefined;
        i.read ||= done;
      }
    }
    else if (path.endsWith("/delete")) {
      const ids = new Set<string>(req.postDataJSON().ids);
      items.splice(0, items.length, ...items.filter((i) => !ids.has(i.id)));
    } else if (req.method() === "PATCH") {
      const it = items.find((i) => path.endsWith(`/${i.id}`));
      if (it) it.read = true;
    } else if (req.method() === "DELETE") {
      items.splice(0, items.length, ...items.filter((i) => !path.endsWith(`/${i.id}`)));
    }
    return route.fulfill({ json: { success: true } });
  });
  // Task names for the "from" line, added to whatever the backend has.
  await page.route(/\/api\/schedules$/, async (route) => {
    if (route.request().method() !== "GET") return route.fallback();
    const res = await route.fetch();
    const { tasks } = (await res.json()) as { tasks: ScheduledTask[] };
    const task = (id: string, title: string) => ({ ...(tasks[0] ?? {}), id, title, enabled: true }) as ScheduledTask;
    await route.fulfill({
      json: { tasks: [...tasks, task(MAIL_TASK, "Check my emails every monday morning"), task(PRICE_TASK, "Lisbon flight price")] },
    });
  });
  return calls;
}

/** Also keeps a copy for the owner's review when QA_SHOTS names a folder. */
async function keep(page: Page, testInfo: TestInfo, name: string) {
  await shot(page, testInfo, name);
  const dir = process.env.QA_SHOTS;
  if (dir) {
    mkdirSync(dir, { recursive: true });
    await page.screenshot({ path: `${dir}/${name}.png` });
  }
}

async function openInbox(page: Page) {
  await page.getByRole("button", { name: /^Inbox/ }).first().click();
  await expect(page.getByRole("heading", { name: "Inbox", level: 1 })).toBeVisible();
}

for (const dark of [false, true]) {
  test(`Inbox reads like messages, with the flood folded into one (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.clock.setSystemTime(NOW);
    const items = seed(undefined, NOW);
    await fakeInbox(page, items);
    await openApp(page, { dark, waitForModel: false });
    await openInbox(page);

    // 300 copies of the same late notice are one message.
    const late = page.getByRole("listitem").filter({ hasText: "ran late" });
    await expect(late).toHaveCount(1);
    await expect(late.getByText("Posted 300 times", { exact: false })).toBeVisible();

    // The step waiting for an OK is named, with both choices.
    const ok = page.getByRole("region", { name: "Needs your OK" });
    await expect(ok.getByText("Send the weekly summary to team@acme.example").first()).toBeVisible();
    await expect(ok.getByRole("button", { name: "Approve" })).toBeVisible();
    await expect(ok.getByRole("button", { name: "Approve" })).toHaveCount(1);
    await expect(ok.getByRole("button", { name: "Do it in the chat" })).toHaveCount(1);
    await expect(ok.getByRole("button", { name: "Don’t do this" })).toHaveCount(2);

    // Groups have no counts.
    await expect(page.getByRole("heading", { name: "Today", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Earlier", exact: true })).toBeVisible();

    // One-line "•" bullets become a real list, clamped until "Show more".
    const result = page.getByRole("listitem").filter({ hasText: "3 emails need a reply" });
    await expect(result.locator("li").filter({ hasText: "Itoya" })).toHaveCount(1);
    await expect(result.getByRole("button", { name: "Show more" })).toBeVisible();
    await keep(page, testInfo, `inbox-${dark ? "dark" : "light"}`);

    await result.getByRole("button", { name: "Show more" }).click();
    await expect(result.getByRole("button", { name: "Show less" })).toBeVisible();
    await expect(result.getByText("School: trip form due Monday")).toBeVisible();
    await keep(page, testInfo, `inbox-${dark ? "dark" : "light"}-expanded`);
  });
}

test("Dismiss can be undone, Mark all read clears the dots, Clear inbox asks first", async ({ page }) => {
  const items = seed();
  const calls = await fakeInbox(page, items);
  await openApp(page, { waitForModel: false });
  await openInbox(page);

  // Dismissing the folded notice and taking it back deletes nothing.
  const late = page.getByRole("listitem").filter({ hasText: "ran late" });
  await late.hover();
  await late.getByRole("button", { name: "Dismiss" }).click();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("listitem").filter({ hasText: "ran late" })).toHaveCount(1);

  // A second dismiss sticks and removes every copy in one request.
  await page.getByRole("listitem").filter({ hasText: "ran late" }).hover();
  await page.getByRole("listitem").filter({ hasText: "ran late" }).getByRole("button", { name: "Dismiss" }).click();
  await expect.poll(() => calls.filter((c) => c === "POST /api/inbox/delete").length, { timeout: 8000 }).toBe(1);
  expect(items.some((i) => i.id.startsWith("late-"))).toBe(false);

  await page.getByRole("button", { name: "Mark all read" }).click();
  await expect(page.getByRole("button", { name: "Mark all read" })).toHaveCount(0);
  await expect(page.getByText("Unread:", { exact: false })).toHaveCount(0);

  // Clear inbox: Cancel keeps everything, confirming empties it.
  await page.getByRole("button", { name: "Clear inbox" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Clear your inbox?" });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByText("3 emails need a reply")).toBeVisible();
  await page.getByRole("button", { name: "Clear inbox" }).click();
  await page.getByRole("alertdialog", { name: "Clear your inbox?" }).getByRole("button", { name: "Clear inbox" }).click();
  await expect(page.getByText("Nothing new")).toBeVisible();
  expect(items).toEqual([]);
});

test("In a short window the feed scrolls and the actions stay reachable", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1100, height: 560 });
  await fakeInbox(page, seed());
  await openApp(page, { dark: true, waitForModel: false });
  await openInbox(page);
  await expect(page.getByRole("button", { name: "Clear inbox" })).toBeInViewport();
  const approve = page.getByRole("button", { name: "Approve" });
  await approve.scrollIntoViewIfNeeded();
  await expect(approve).toBeInViewport();
  // Nothing spills sideways.
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await keep(page, testInfo, "inbox-short-window-dark");
});

test("Do it in the chat opens the conversation with the step filled in, not sent", async ({ page, request }) => {
  const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
  const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
  const chat = await (await request.post(`${backend}/api/chats`, { headers, data: { title: "Lisbon fares run" } })).json();
  await fakeInbox(page, seed(chat.id));
  await openApp(page, { waitForModel: false });
  await openInbox(page);
  await page.getByRole("button", { name: "Do it in the chat" }).click();
  await expect(page.locator("textarea:visible").first()).toHaveValue(
    "Go ahead with this step now: Save the fare table to Documents/lisbon-fares.xlsx",
  );
});

test("An empty inbox says what will show up and where to start", async ({ page }, testInfo) => {
  await fakeInbox(page, []);
  await openApp(page, { waitForModel: false });
  await openInbox(page);
  await expect(page.getByText("Nothing new")).toBeVisible();
  await expect(page.getByRole("button", { name: "Schedule a task" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Clear inbox" })).toHaveCount(0);
  await keep(page, testInfo, "inbox-empty-light");
});

/** The Inbox / Done switch. */
function tabs(page: Page) {
  const list = page.getByRole("tablist", { name: "Show" });
  return { inbox: list.getByRole("tab", { name: "Inbox" }), done: list.getByRole("tab", { name: "Done" }) };
}

for (const dark of [false, true]) {
  test(`Handled messages move to Done and can come back (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.clock.setSystemTime(NOW);
    const items = seed(undefined, NOW);
    const calls = await fakeInbox(page, items);
    await openApp(page, { dark, waitForModel: false });
    await openInbox(page);
    const t = tabs(page);
    await expect(t.inbox).toHaveAttribute("aria-selected", "true");

    // Done starts empty and says how things get there.
    await t.done.click();
    await expect(page.getByText("Nothing done yet")).toBeVisible();
    await expect(page.getByRole("button", { name: "Clear done" })).toHaveCount(0);
    await keep(page, testInfo, `inbox-done-empty-${dark ? "dark" : "light"}`);
    await t.inbox.click();

    // Turning a step down leaves Needs your OK; the other step stays pinned.
    const ok = page.getByRole("region", { name: "Needs your OK" });
    await ok.getByRole("listitem").filter({ hasText: "lisbon-fares.xlsx" }).getByRole("button", { name: "Don’t do this" }).click();
    await expect(ok.getByText("lisbon-fares.xlsx")).toHaveCount(0);
    await expect(ok.getByRole("button", { name: "Approve" })).toHaveCount(1);

    // A double click on Mark done moves the result once.
    const result = page.getByRole("listitem").filter({ hasText: "The Lisbon flight dropped" });
    await result.hover();
    await result.getByRole("button", { name: "Mark done" }).dblclick();
    await expect(result).toHaveCount(0);

    // The folded flood moves as one: every copy is done.
    const late = page.getByRole("listitem").filter({ hasText: "ran late" });
    await late.hover();
    await late.getByRole("button", { name: "Mark done" }).click();
    await expect(late).toHaveCount(0);
    expect(items.filter((i) => i.id.startsWith("late-") && !i.done_at)).toHaveLength(0);
    expect(calls.filter((c) => c === "POST /api/inbox/done")).toHaveLength(3);

    // Done lists them, without the choices that were already made.
    await t.done.click();
    await expect(page.getByText("The Lisbon flight dropped to €365")).toBeVisible();
    await expect(page.getByText("Save the fare table to Documents/lisbon-fares.xlsx")).toBeVisible();
    await expect(page.getByRole("button", { name: "Don’t do this" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Do it in the chat" })).toHaveCount(0);
    await expect(page.getByRole("listitem").filter({ hasText: "ran late" }).getByText("Posted 300 times", { exact: false })).toBeVisible();
    await keep(page, testInfo, `inbox-done-${dark ? "dark" : "light"}`);

    // Move back: the step is waiting for an OK again.
    const declined = page.getByRole("listitem").filter({ hasText: "lisbon-fares.xlsx" });
    await declined.hover();
    await declined.getByRole("button", { name: "Move back to Inbox" }).click();
    await t.inbox.click();
    await expect(ok.getByRole("button", { name: "Do it in the chat" })).toHaveCount(1);

    // Clear done asks first, then empties only Done.
    await t.done.click();
    await page.getByRole("button", { name: "Clear done" }).click();
    const dialog = page.getByRole("alertdialog", { name: "Clear Done?" });
    await dialog.getByRole("button", { name: "Clear done" }).click();
    await expect(page.getByText("Nothing done yet")).toBeVisible();
    expect(items.some((i) => i.done_at)).toBe(false);
    await t.inbox.click();
    await expect(page.getByText("3 emails need a reply")).toBeVisible();
    await expect(ok.getByRole("button", { name: "Approve" })).toHaveCount(1);
  });
}

test("Opening the conversation moves the message to Done, and an empty Inbox says you're caught up", async ({ page, request }, testInfo) => {
  const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
  const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
  const chat = await (await request.post(`${backend}/api/chats`, { headers, data: { title: "Morning emails" } })).json();
  const items = seed(chat.id).filter((i) => i.id === "res-1");
  items[0].chat_id = chat.id;
  await fakeInbox(page, items);
  await page.setViewportSize({ width: 1100, height: 560 });
  await openApp(page, { waitForModel: false });
  await openInbox(page);
  await page.getByRole("button", { name: "Open conversation" }).click();
  await expect.poll(() => items[0].done_at).toBeTruthy();
  expect(items[0].read).toBe(true);

  await openInbox(page);
  await expect(page.getByText("All caught up")).toBeVisible();
  await expect(page.getByRole("button", { name: "Clear inbox" })).toHaveCount(0);
  await tabs(page).done.click();
  await expect(page.getByText("3 emails need a reply")).toBeVisible();
  // Opening it again from Done keeps it there.
  await page.getByRole("button", { name: "Open conversation" }).click();
  await openInbox(page);
  await tabs(page).done.click();
  await expect(page.getByText("3 emails need a reply")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await keep(page, testInfo, "inbox-done-short-window-light");
});
