// Group chat look: the thread reads like a chat. Your messages are bubbles on the right; each member's are on
// the left with their avatar and name in their own colour; messages from one speaker cluster; a quiet time
// divider sits between clusters; a reply of several paragraphs is several short bubbles. "@" in the message box
// opens a menu of the members. A group chat's sidebar row shows its avatars and the latest words.
import type { APIRequestContext, Locator, Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, removeCrew, send, shot as saveShot, waitForTurnEnd } from "./helpers";

// Also keep the screenshots as files for the owner's look (QA_SHOTS=<folder>).
async function shot(page: Page, testInfo: TestInfo, name: string) {
  await saveShot(page, testInfo, name);
  if (process.env.QA_SHOTS) await page.screenshot({ path: `${process.env.QA_SHOTS}/${name.replace(/[^\w-]+/g, "-")}.png` });
}

const backend = () => `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = () => ({ "x-zwork-token": process.env.E2E_TOKEN || "e2e" });
const NAMES = ["Maxine Ops", "Orla Notes", "Pip Quick"];
const COLORS = ["#d97757", "#3d7bd9", "#7a3dd9"];

async function addCrew(request: APIRequestContext) {
  for (const [i, name] of NAMES.entries()) {
    const res = await request.post(`${backend()}/api/crew`, {
      headers: headers(),
      data: { name, color: COLORS[i], instructions: `${name.split(" ")[0]} helps with ${name.split(" ")[1].toLowerCase()}.` },
    });
    expect(res.ok(), `add ${name}`).toBe(true);
  }
}

/** Delete the group chats these tests made, so each test's sidebar shows only its own. */
async function removeGroupChats(request: APIRequestContext) {
  const res = await request.get(`${backend()}/api/chats`, { headers: headers() });
  const { chats } = (await res.json()) as { chats: { id: string; crew_ids?: string[] }[] };
  for (const c of chats.filter((c) => c.crew_ids?.length)) await request.delete(`${backend()}/api/chats/${c.id}`, { headers: headers() });
}

test.beforeEach(async ({ request }) => {
  await removeGroupChats(request);
  await removeCrew(request, NAMES);
  await addCrew(request);
});
test.afterEach(async ({ request }) => {
  await removeGroupChats(request);
  await removeCrew(request, NAMES);
});

async function startGroup(page: Page, names: string[]) {
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  for (const n of names) await dialog.getByRole("checkbox", { name: n }).check({ force: true });
  await dialog.getByRole("button", { name: "Start chat" }).click();
  await expect(page.getByTestId("group-empty")).toBeVisible();
}

/** The group's chat as the app loads it, with these messages instead (a thread with a history). */
async function withHistory(page: Page, request: APIRequestContext) {
  const crew = (await (await request.get(`${backend()}/api/crew`, { headers: headers() })).json()) as { id: string; name: string }[];
  const id = (n: string) => crew.find((m) => m.name === n)!.id;
  const day = 86_400_000;
  const today = new Date();
  today.setHours(10, 5, 0, 0);
  const yesterday = new Date(today.getTime() - day);
  yesterday.setHours(15, 42, 0, 0);
  const t = yesterday.getTime();
  const msg = (n: number, role: string, content: string, at: number, speaker?: string) => ({ id: `m${n}`, role, content, created_at: at, ...(speaker ? { speaker } : {}) });
  const messages = [
    msg(1, "user", "@Maxine can you list the steps?", t),
    msg(2, "assistant", "First short paragraph.\n\nSecond short paragraph.\n\nThird and last one.", t + 20_000, id("Maxine Ops")),
    msg(3, "assistant", "Pip here, adding one thing.", t + 40_000, id("Pip Quick")),
    msg(4, "assistant", "And a second note from Pip.", t + 60_000, id("Pip Quick")),
    msg(5, "user", "thanks both", today.getTime()),
  ];
  await page.route(
    (u) => /^\/api\/chats\/[^/]+$/.test(u.pathname),
    async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      const res = await route.fetch();
      const body = await res.json();
      if (!body.crew_ids?.length) return route.fulfill({ response: res, json: body });
      await route.fulfill({ response: res, json: { ...body, messages } });
    },
  );
  // The chat list too, so the sidebar row matches the thread: the last message is yours.
  await page.route(
    (u) => u.pathname === "/api/chats",
    async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      const res = await route.fetch();
      const body = (await res.json()) as { chats: { crew_ids?: string[] }[] };
      const chats = body.chats.map((c) => (c.crew_ids?.length ? { ...c, last_preview: "thanks both", last_speaker: "" } : c));
      await route.fulfill({ response: res, json: { ...body, chats } });
    },
  );
}

const rgb = (s: string) => (s.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
const lum = ([r, g, b]: number[]) => {
  const f = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
const ratio = (a: number[], b: number[]) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
const color = (l: Locator) => l.evaluate((el) => getComputedStyle(el).color);
const pageBg = (page: Page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);

for (const dark of [false, true]) {
  test(`the thread clusters, splits replies, and divides by time (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await page.setViewportSize({ width: 1100, height: 760 });
    await openApp(page, { dark });
    await startGroup(page, NAMES);
    await send(page, "[e2e:who] hello group");
    await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.").or(page.getByTestId("group-thread").getByText(/ here\.$/)).first()).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await withHistory(page, request);
    await page.reload();
    await page.getByRole("button", { name: /Maxine Ops, Orla Notes, Pip Quick|hello group/ }).first().click();
    const thread = page.getByTestId("group-thread");
    await expect(thread).toBeVisible();

    // Quiet time dividers: one for yesterday, one for today.
    await expect(page.getByTestId("group-divider")).toHaveCount(2);
    await expect(page.getByTestId("group-divider").first()).toHaveText(/^Yesterday \d{1,2}:\d{2}/);
    await expect(page.getByTestId("group-divider").last()).toHaveText(/^Today \d{1,2}:\d{2}/);

    // Name once per cluster: Pip spoke twice in a row, and his name appears once.
    await expect(thread.getByText("Pip Quick", { exact: true })).toHaveCount(1);
    await expect(thread.getByText("Maxine Ops", { exact: true })).toHaveCount(1);

    // A reply of three paragraphs is three bubbles, stacked tightly on the left.
    const bubbles = ["First short paragraph.", "Second short paragraph.", "Third and last one."].map((t) => thread.getByText(t, { exact: true }));
    const boxes = [];
    for (const b of bubbles) boxes.push((await b.locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!);
    for (let i = 1; i < boxes.length; i++) {
      expect(boxes[i].y, "bubbles stack").toBeGreaterThan(boxes[i - 1].y + boxes[i - 1].height - 1);
      expect(boxes[i].y - (boxes[i - 1].y + boxes[i - 1].height), "tight gap inside a cluster").toBeLessThanOrEqual(4);
      expect(Math.abs(boxes[i].x - boxes[0].x), "same left edge").toBeLessThan(1);
    }
    // Pip's two messages cluster too: a tight gap between them.
    const p1 = (await thread.getByText("Pip here, adding one thing.").locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!;
    const p2 = (await thread.getByText("And a second note from Pip.").locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!;
    expect(p2.y - (p1.y + p1.height), "Pip's messages cluster").toBeLessThanOrEqual(4);

    // Yours is on the right, theirs on the left.
    const mine = (await thread.getByText("thanks both").locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!;
    const tb = (await thread.boundingBox())!;
    expect(mine.x + mine.width, "your bubble hugs the right edge").toBeGreaterThan(tb.x + tb.width - 6);
    expect(boxes[0].x, "a member's bubble starts left of yours").toBeLessThan(mine.x);

    // Each name is in its member's own colour, and reads (4.5:1) on the page.
    const bg = rgb(await pageBg(page));
    for (const name of ["Maxine Ops", "Pip Quick"]) {
      const c = rgb(await color(thread.getByText(name, { exact: true })));
      expect(ratio(c, bg), `${name} reads on the page`).toBeGreaterThanOrEqual(4.5);
    }
    expect(await color(thread.getByText("Maxine Ops", { exact: true }))).not.toBe(await color(thread.getByText("Pip Quick", { exact: true })));
    // One row in the sidebar, and it shows the latest message: yours.
    await expect(page.getByTestId("group-row-preview")).toHaveCount(1);
    await expect(page.getByTestId("group-row-preview")).toHaveText("You: thanks both");
    await shot(page, testInfo, `thread ${dark ? "dark" : "light"}`);
  });
}

for (const c of [
  { label: "keyboard", dark: false, size: { width: 1100, height: 700 } },
  { label: "mouse, short window, dark", dark: true, size: { width: 1100, height: 560 } },
]) {
  test(`@ opens a menu of the members (${c.label})`, async ({ page }, testInfo) => {
    await page.setViewportSize(c.size);
    await openApp(page, { dark: c.dark });
    await startGroup(page, NAMES);
    const box = composer(page);
    await box.click();
    await page.keyboard.type("@");
    const menu = page.getByRole("listbox", { name: "Members" });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("option")).toHaveCount(3);
    await expectInsideViewport(page, menu, "mention menu");
    await shot(page, testInfo, `picker ${c.label}`);

    if (c.label === "keyboard") {
      await page.keyboard.press("ArrowDown");
      await expect(menu.getByRole("option", { name: "Orla Notes" })).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("Enter");
      await expect(menu).toHaveCount(0);
      await expect(box).toHaveValue("@Orla ");
      // Esc closes without picking.
      await page.keyboard.type("and @");
      await expect(menu).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
      await expect(box).toHaveValue("@Orla and @");
      await box.fill("@Orla [e2e:paras] hi");
    } else {
      await page.keyboard.type("p");
      await expect(menu.getByRole("option")).toHaveCount(1);
      await menu.getByRole("option", { name: "Pip Quick" }).click();
      await expect(box).toHaveValue("@Pip ");
      await box.fill("@Pip [e2e:paras] hi");
    }

    await page.keyboard.press("Enter"); // no menu open: Enter sends
    // The sent @name is a coloured chip in your bubble, and the member answers in short bubbles.
    const who = c.label === "keyboard" ? "Orla" : "Pip";
    await expect(page.getByTestId("group-thread").getByText(`@${who}`, { exact: true })).toBeVisible();
    await expect(page.getByTestId("group-thread").getByText("Third and last one.")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await expect(page.getByTestId("group-thread").getByText("First short paragraph.", { exact: true })).toBeVisible();
    await shot(page, testInfo, `sent ${c.label}`);
  });
}

test("a hand-typed @name still works without the menu", async ({ page }) => {
  await openApp(page);
  await startGroup(page, NAMES);
  await composer(page).fill("[e2e:who] @Pip no menu please");
  await expect(page.getByRole("listbox", { name: "Members" })).toHaveCount(0); // "@Pip" mid-text, not at the caret's "@"
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("group-thread").getByText("Pip Quick here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
});

for (const dark of [false, true]) {
  test(`a typing bubble shows who is replying, then "Seen by" under your message (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await openApp(page, { dark });
    await startGroup(page, NAMES);
    await send(page, "[e2e:pause] @Orla think it over");
    await expect(page.getByTestId("group-replying")).toContainText("Orla Notes is replying", { timeout: 30_000 });
    const typing = page.getByTestId("group-typing");
    await expect(typing).toHaveCount(1);
    await expect(typing).toHaveAttribute("title", "Orla Notes is replying");
    await shot(page, testInfo, `typing ${dark ? "dark" : "light"}`);
    await waitForTurnEnd(page);
    await expect(page.getByTestId("group-replying")).not.toContainText("is replying");
    await expect(typing).toHaveCount(0);
    await expect(page.getByTestId("group-seen")).toHaveText("Seen by Orla");
    await shot(page, testInfo, `seen ${dark ? "dark" : "light"}`);
  });
}

test("a working member shows once: the typing dots give way to their reply's live status", async ({ page }, testInfo) => {
  await openApp(page);
  await startGroup(page, NAMES);
  await send(page, "[e2e:slowtool] @Orla run the slow job");
  const thread = page.getByTestId("group-thread");
  // While the command runs, the reply carries a live, shimmering status, and there are no typing dots beside it.
  const live = thread.locator(".shimmer-text").first();
  await expect(live).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("group-typing")).toHaveCount(0);
  await expect(thread.getByRole("button", { name: /1 step/ })).toHaveCount(0);
  await expect(thread.getByText(/Running a command/)).toHaveCount(1); // folded: the status once, not the step list too
  await shot(page, testInfo, "working once");
  await expect(thread.getByText("Slow job finished.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
});

test('a member\'s reply never starts with their own "Name:"', async ({ page }) => {
  await openApp(page);
  await startGroup(page, NAMES);
  await send(page, "[e2e:label] @Pip say hi");
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText("labelled hello.", { exact: true })).toBeVisible({ timeout: 30_000 });
  await expect(thread.getByText(/Pip Quick: labelled/)).toHaveCount(0);
  await waitForTurnEnd(page);
});

test("a group chat's sidebar row shows its avatars and the latest words", async ({ page }, testInfo) => {
  await openApp(page);
  await startGroup(page, NAMES);
  await send(page, "[e2e:who] @Pip are you there");
  await expect(page.getByTestId("group-thread").getByText("Pip Quick here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByTestId("group-row-preview").first()).toBeVisible({ timeout: 15_000 });
  const li = page.getByTestId("group-row-preview").first().locator("xpath=ancestor::li[1]");
  await expect(li.locator('[role="img"]')).toHaveCount(3);
  await expect(page.getByTestId("group-row-preview").first()).toContainText("Pip: Pip Quick here.");
  // Overlapping avatars are cut apart by a mask, not by a ring in the sidebar colour (a pale circle on
  // a translucent sidebar). Only the last, topmost avatar is uncut.
  const masks = await li.locator('[role="img"]').evaluateAll((els) =>
    els.map((el) => ({ ring: getComputedStyle(el).boxShadow, mask: getComputedStyle(el.parentElement!).maskImage })),
  );
  expect(masks.map((m) => m.mask.startsWith("radial-gradient"))).toEqual([true, true, false]);
  for (const m of masks) expect(m.ring).toBe("none");
  await shot(page, testInfo, "sidebar row");
});

test("the hover bar sits beside a bubble, never over it, and my messages can be edited (900px)", async ({ page, request }, testInfo) => {
  await page.setViewportSize({ width: 900, height: 700 });
  await openApp(page);
  await startGroup(page, NAMES);
  await send(page, "[e2e:who] hello group");
  await expect(page.getByTestId("group-thread").getByText(/ here\.$/).first()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await withHistory(page, request);
  await page.reload();
  await page.getByRole("button", { name: /Maxine Ops, Orla Notes, Pip Quick|hello group/ }).first().click();
  const thread = page.getByTestId("group-thread");
  await expect(thread).toBeVisible();

  // A member's message: the bar appears on hover and does not cross the bubble.
  const bubble = thread.getByText("First short paragraph.", { exact: true });
  await bubble.hover();
  const bar = page.getByRole("button", { name: "Regenerate" }).first().locator("xpath=..");
  await expect(bar).toBeVisible();
  const b = (await bubble.locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!;
  const r = (await bar.boundingBox())!;
  expect(r.x, "bar starts right of the bubble").toBeGreaterThanOrEqual(b.x + b.width - 0.5);
  await expectInsideViewport(page, bar, "hover bar");
  await shot(page, testInfo, "hover bar member");

  // My message: Edit message is there, to the left of the bubble.
  const mine = thread.getByText("thanks both", { exact: true });
  await mine.hover();
  const edit = page.getByRole("button", { name: "Edit message" }).last();
  await expect(edit).toBeVisible();
  const mb = (await mine.locator("xpath=ancestor::div[contains(@style,'border-radius')][1]").boundingBox())!;
  const eb = (await edit.boundingBox())!;
  expect(eb.x + eb.width, "edit sits left of the bubble").toBeLessThanOrEqual(mb.x + 0.5);
  await shot(page, testInfo, "hover bar mine");
});
