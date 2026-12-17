// Group chat (THE-152): start one from the Crew page with up to four members.
// You can always type. Each message is answered in turn by one member (the @named one, else the
// first), plus at most two hand-offs when a reply @mentions another member.
import type { APIRequestContext } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, removeCrew, send, shot } from "./helpers";

const backend = () => `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = () => ({ "x-zwork-token": process.env.E2E_TOKEN || "e2e" });
const NAMES = ["Maxine Ops", "Orla Notes", "Pip Quick", "Dara Docs", "Eli Extra"];

async function addCrew(request: APIRequestContext) {
  for (const name of NAMES) {
    const res = await request.post(`${backend()}/api/crew`, {
      headers: headers(),
      data: { name, instructions: `${name.split(" ")[0]} helps with ${name.split(" ")[1].toLowerCase()}.` },
    });
    expect(res.ok(), `add ${name}`).toBe(true);
  }
}

test.beforeEach(async ({ request }) => {
  await removeCrew(request, NAMES);
  await addCrew(request);
});
test.afterEach(({ request }) => removeCrew(request, NAMES));

async function startGroup(page: import("@playwright/test").Page, names: string[]) {
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  for (const n of names) await dialog.getByRole("checkbox", { name: n }).check({ force: true });
  await dialog.getByRole("button", { name: "Start chat" }).click();
  await expect(page.getByTestId("group-empty")).toBeVisible();
}


/** The newest group chat, as the backend sees it. */
async function newestGroup(request: APIRequestContext) {
  const { chats } = await (await request.get(`${backend()}/api/chats`, { headers: headers() })).json();
  return chats.find((c: { crew_ids?: string[] }) => c.crew_ids?.length) as { id: string; crew_ids: string[] };
}

/** Waits until every queued message has been answered. */
async function idle(request: APIRequestContext) {
  const { id } = await newestGroup(request);
  await expect
    .poll(async () => (await (await request.get(`${backend()}/api/chats/${id}`, { headers: headers() })).json()).group_busy, { timeout: 40_000 })
    .toBe(false);
}

test("start a group chat, one member answers, @name picks who", async ({ page, request }, testInfo) => {
  await openApp(page);
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  await expect(dialog.getByRole("button", { name: "Start chat" })).toBeDisabled();
  // Four at most: the rest switch off.
  for (const n of NAMES.slice(0, 4)) await dialog.getByRole("checkbox", { name: n }).check({ force: true });
  await expect(dialog.getByText("4 of 4 chosen")).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: NAMES[4] })).toBeDisabled();
  await shot(page, testInfo, "dialog");
  await dialog.getByRole("checkbox", { name: NAMES[3] }).uncheck({ force: true });
  await dialog.getByRole("button", { name: "Start chat" }).click();

  await expect(page.getByTestId("group-empty")).toContainText("Say hi to");
  await shot(page, testInfo, "empty");

  // No @name: the first member answers, and only one reply appears.
  await send(page, "[e2e:who] hello everyone");
  await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await expect(page.getByTestId("group-thread").getByText(/ here\.$/)).toHaveCount(1);

  await send(page, "[e2e:who] @Pip what do you think?");
  await expect(page.getByTestId("group-thread").getByText("Pip Quick here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await expect(page.getByTestId("group-thread").getByText(/ here\.$/)).toHaveCount(2);
  await shot(page, testInfo, "thread");
});

test("you can type ahead while a member replies; answers come in order", async ({ page, request }, testInfo) => {
  // THE-209: while answers come in, the app asks only for the newest messages, not the whole chat.
  const froms: number[] = [];
  page.on("request", (r) => {
    const m = /\/api\/chats\/[^/?]+\?from=(\d+)$/.exec(r.url());
    if (m) froms.push(Number(m[1]));
  });
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:slow] @Orla count for me");
  // The composer stays open: the next messages are sent at once and show in the thread.
  await expect(composer(page)).toBeEnabled();
  await send(page, "[e2e:who] @Maxine you too");
  await send(page, "[e2e:who] and @Orla again");
  await expect(page.getByTestId("group-thread").getByText("[e2e:who] @Maxine you too")).toBeVisible();
  await expect(page.getByTestId("group-thread").getByText("[e2e:who] and @Orla again")).toBeVisible();
  await shot(page, testInfo, "typed-ahead");
  // Each is answered when it is its turn, by the member it names: Orla's count, then Maxine, then Orla.
  await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.")).toBeVisible({ timeout: 40_000 });
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toBeVisible({ timeout: 40_000 });
  await idle(request);
  const text = await page.locator("main").innerText();
  expect(text.indexOf("part40.")).toBeLessThan(text.indexOf("Maxine Ops here."));
  expect(text.indexOf("Maxine Ops here.")).toBeLessThan(text.indexOf("Orla Notes here."));
  expect(Math.max(0, ...froms)).toBeGreaterThan(0);
  // Every message shows exactly once after the partial fetches.
  await expect(page.getByTestId("group-thread").getByText("[e2e:who] @Maxine you too")).toHaveCount(1);
  await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.")).toHaveCount(1);

  // The backend sends the tail from `from`, and everything when `from` is past the end.
  const { id } = await newestGroup(request);
  const all = await (await request.get(`${backend()}/api/chats/${id}`, { headers: headers() })).json();
  const tail = await (await request.get(`${backend()}/api/chats/${id}?from=2`, { headers: headers() })).json();
  expect(tail.from).toBe(2);
  expect(tail.messages.map((m: { id: string }) => m.id)).toEqual(all.messages.slice(2).map((m: { id: string }) => m.id));
  const past = await (await request.get(`${backend()}/api/chats/${id}?from=999`, { headers: headers() })).json();
  expect(past.from).toBe(0);
  expect(past.messages.length).toBe(all.messages.length);
});

test("a reply keeps filling in after you type below it", async ({ page, request }) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:slow] @Orla count for me");
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText(/part3\./).first()).toBeVisible({ timeout: 30_000 });
  // Typed while Orla's reply is half written: her row is no longer the last one, and must still update.
  await send(page, "[e2e:who] @Maxine you too");
  await expect(thread.getByText(/part40\./).first()).toBeVisible({ timeout: 30_000 });
  await expect(thread.getByText("Maxine Ops here.")).toBeVisible({ timeout: 40_000 });
  await idle(request);
});

test("Stop ends the reply being written and the message waiting still gets its answer", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:slow] @Orla count for me");
  await send(page, "[e2e:who] @Maxine you too");
  await page.getByRole("button", { name: "Stop reply" }).click();
  await shot(page, testInfo, "stopped");
  // Maxine's message was waiting: it is answered, and Orla's count never reaches the end.
  await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await expect(page.getByTestId("group-thread").getByText(/part40\./)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Stop reply" })).toHaveCount(0);
});

test("Stop pressed the moment a reply starts still ends it", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[1]]);
  const { id } = await newestGroup(request);
  // A slow computer can take a moment to start the reply; Stop pressed in that moment must still count.
  const sent = await request.post(`${backend()}/api/chats/${id}/group/send`, {
    headers: headers(),
    data: { message: "[e2e:slow] count for me", model: "e2e" },
  });
  expect(sent.ok()).toBe(true);
  expect((await request.post(`${backend()}/api/chats/${id}/stop`, { headers: headers() })).ok()).toBe(true);
  // The count runs about 8 seconds when nothing stops it.
  await expect
    .poll(async () => (await (await request.get(`${backend()}/api/chats/${id}`, { headers: headers() })).json()).group_busy, { timeout: 4_000 })
    .toBe(false);
  await page.waitForTimeout(1_000);
  const chat = await (await request.get(`${backend()}/api/chats/${id}`, { headers: headers() })).json();
  expect(JSON.stringify(chat.messages)).not.toContain("part40.");
  await expect(page.getByRole("button", { name: "Stop reply" })).toHaveCount(0);
  await shot(page, testInfo, "stopped-at-start");
});

test("Stop on a reply that names someone hands nothing over", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:slowpass] @Maxine go");
  await page.getByRole("button", { name: "Stop reply" }).click();
  await expect(page.getByRole("button", { name: "Stop reply" })).toHaveCount(0, { timeout: 15_000 });
  await idle(request);
  // Orla was named, but the reply was stopped, so she never starts.
  await expect(page.getByTestId("group-thread").getByText(/here\. @\w+ baton/)).toHaveCount(0);
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toHaveCount(0);
  await shot(page, testInfo, "stopped-no-hand-off");
});

test("a reply that @mentions someone hands over, at most four times", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1], NAMES[2]]);
  await send(page, "[e2e:chain] start the relay");
  // Maxine names Orla, Orla names Pip, Pip names Maxine, Maxine names Orla, Orla names Pip: no more after four hand-offs.
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText(/ here\. @\w+ baton$/)).toHaveCount(5, { timeout: 60_000 });
  await idle(request);
  await expect(thread.getByText(/ here\. @\w+ baton$/)).toHaveCount(5);
  await expect(thread.getByText("Orla Notes here. @Pip baton")).toHaveCount(2);
  await shot(page, testInfo, "hand-off");
});

test("members can be added and removed after the chat starts", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0]]);
  await page.getByRole("button", { name: /^Group members:/ }).click();
  const sheet = page.getByRole("dialog", { name: "Group members" });
  // The only member can't be removed.
  await sheet.getByRole("button", { name: "Remove Maxine Ops" }).click();
  await expect(sheet.getByRole("alert")).toContainText("needs at least one member");
  await sheet.getByRole("button", { name: "Add Orla Notes" }).click();
  await expect(sheet.getByText("2 of 4")).toBeVisible();
  await sheet.getByRole("button", { name: "Remove Maxine Ops" }).click();
  await expect(sheet.getByText("1 of 4")).toBeVisible();
  await shot(page, testInfo, "members");
  await sheet.getByRole("button", { name: "Done" }).click();
  // The thread says who you added and removed, and the group answers with who is left.
  await expect(page.getByTestId("group-thread").getByText("You added Orla Notes")).toBeVisible();
  await expect(page.getByTestId("group-thread").getByText("You removed Maxine Ops")).toBeVisible();
  await send(page, "[e2e:who] hello");
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  expect((await newestGroup(request)).crew_ids).toHaveLength(1);
});

test("the group is renamed in its group panel, and the thread says so", async ({ page }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  // The name in the header opens the group panel, where the name lives with everything else about the group.
  await page.getByRole("button", { name: /^Group info:/ }).click();
  const sheet = page.getByRole("dialog", { name: "Group members" });
  const name = sheet.getByRole("textbox", { name: "Group name" });
  // Blank isn't a name: nothing to save.
  await name.fill("   ");
  await expect(sheet.getByRole("button", { name: "Save" })).toHaveCount(0);
  await name.fill("Weekend planning");
  await name.press("Enter");
  await expect(sheet.getByRole("button", { name: "Save" })).toHaveCount(0);
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("button", { name: "Group info: Weekend planning" })).toBeVisible();
  await expect(page.getByTestId("group-thread").getByText("You renamed the group to “Weekend planning”")).toHaveCount(1);
  await shot(page, testInfo, "renamed");
});

test("a regenerated group reply is answered again in turn", async ({ page, request }) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:who] @Orla hello");
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await page.getByRole("button", { name: "Regenerate" }).click();
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toHaveCount(1, { timeout: 30_000 });
  await idle(request);
  await expect(page.getByTestId("group-thread").getByText(/ here\.$/)).toHaveCount(1);
  // Still one copy of your message, in the thread and in the saved chat.
  await expect(page.getByTestId("group-thread").getByText("[e2e:who] @Orla hello")).toHaveCount(1);
  const { id } = await newestGroup(request);
  const saved = await (await request.get(`${backend()}/api/chats/${id}`, { headers: headers() })).json();
  expect(saved.messages.filter((m: { role: string }) => m.role === "user")).toHaveLength(1);
});

test("Regenerate waits while the group is still answering", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:who] @Orla hello");
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await expect(page.getByRole("button", { name: "Regenerate" })).toHaveCount(1);
  // A long answer is running: asking again now would land after it, away from its question.
  await send(page, "[e2e:slow] keep going");
  await expect(page.getByRole("button", { name: "Regenerate" })).toHaveCount(0, { timeout: 10_000 });
  await shot(page, testInfo, "busy");
  await idle(request);
  await expect(page.getByRole("button", { name: "Regenerate" }).first()).toBeVisible({ timeout: 10_000 });
});

test("the group stops replying at the hourly cap and says so", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  // The e2e backend allows 6 replies an hour.
  for (let i = 1; i <= 6; i++) {
    await send(page, `[e2e:who] message ${i}`);
    await expect(page.getByTestId("group-thread").getByText(/ here\.$/)).toHaveCount(i, { timeout: 30_000 });
    await idle(request);
  }
  await send(page, "[e2e:who] one more");
  await expect(page.getByTestId("group-thread").getByText(/taking a break/)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("group-thread").getByText(/ here\.$/)).toHaveCount(6);
  await shot(page, testInfo, "cap");
});

test("a removed member shows as a former member; an empty group says so", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:who] @Orla hi");
  await expect(page.getByTestId("group-thread").getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await idle(request);
  await removeCrew(request, [NAMES[1]]);
  await page.reload();
  await page.getByRole("button", { name: new RegExp(`${NAMES[0]}, ${NAMES[1]}`) }).first().click();
  await expect(page.getByText("A former member").first()).toBeVisible({ timeout: 15_000 });
  await shot(page, testInfo, "former");
  // Everyone gone: sending explains what happened.
  await removeCrew(request, [NAMES[0]]);
  await page.reload();
  await page.getByRole("button", { name: new RegExp(`${NAMES[0]}, ${NAMES[1]}`) }).first().click();
  await expect(page.getByText("A former member").first()).toBeVisible({ timeout: 15_000 });
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(1);
  await send(page, "anyone there?");
  await expect(page.getByTestId("group-thread").getByText(/removed from your crew/)).toBeVisible({ timeout: 30_000 });
  await shot(page, testInfo, "everyone-gone");
});

for (const c of [
  { label: "short window", dark: false, size: { width: 1100, height: 560 } },
  { label: "dark, narrow", dark: true, size: { width: 760, height: 600 } },
]) {
  test(`group chat fits on screen (${c.label})`, async ({ page, request }, testInfo) => {
    await page.setViewportSize(c.size);
    await openApp(page, { dark: c.dark });
    await page.getByRole("button", { name: "Crew", exact: true }).click();
    await page.getByRole("button", { name: "New group chat" }).click();
    const dialog = page.getByRole("dialog", { name: "New group chat" });
    await expectInsideViewport(page, dialog, "group chat dialog");
    await shot(page, testInfo, "dialog");
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await startGroup(page, [NAMES[0], NAMES[1], NAMES[2]]);
    await expectInsideViewport(page, page.getByTestId("group-empty"), "empty state");
    await send(page, "[e2e:long] @Orla tell me a lot");
    await expect(page.getByText("That is the end of the long answer.")).toBeVisible({ timeout: 30_000 });
    await idle(request);
    await expect(composer(page)).toBeVisible();
    await expectInsideViewport(page, composer(page), "composer");
    await page.getByRole("button", { name: /^Group members:/ }).click();
    const sheet = page.getByRole("dialog", { name: "Group members" });
    await expectInsideViewport(page, sheet, "members sheet");
    await shot(page, testInfo, "members");
    await sheet.getByRole("button", { name: "Done" }).click();
    await shot(page, testInfo, "thread");
  });
}
