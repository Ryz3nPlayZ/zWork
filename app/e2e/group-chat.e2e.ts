// Group chat (THE-152): start one from the Crew page with up to four members.
// A message gets exactly one answer, from the member you @name or the first one.
import type { APIRequestContext } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, removeCrew, send, shot, waitForTurnEnd } from "./helpers";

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

test("start a group chat, one member answers, @name picks who", async ({ page }, testInfo) => {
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
  await expect(page.getByText("Maxine Ops here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(/ here\.$/)).toHaveCount(1);

  await send(page, "[e2e:who] @Pip what do you think?");
  await expect(page.getByText("Pip Quick here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(/ here\.$/)).toHaveCount(2);
  await shot(page, testInfo, "thread");

  // Names show above each reply.
  await expect(page.getByText("Maxine Ops", { exact: true }).first()).toBeVisible();
  await expect(page.getByText("Pip Quick", { exact: true }).first()).toBeVisible();
});

test("nothing queues behind a live group reply", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:slow] @Orla count for me");
  await expect(page.getByRole("button", { name: "Stop", exact: true })).toBeVisible({ timeout: 30_000 });
  // The composer waits for the reply, and the backend refuses a queued message too.
  await expect(composer(page)).toBeDisabled();
  await expect(composer(page)).toHaveAttribute("placeholder", "Wait for this reply to finish");
  await shot(page, testInfo, "busy");
  const { chats } = await (await request.get(`${backend()}/api/chats`, { headers: headers() })).json();
  const id = chats.find((c: { crew_ids?: string[] }) => c.crew_ids?.length)?.id;
  for (const path of ["follow-up", "steer"]) {
    const res = await request.post(`${backend()}/api/chats/${id}/${path}`, { headers: headers(), data: { message: "@Maxine you too" } });
    expect((await res.json()).queued).toBe(false);
  }
  await waitForTurnEnd(page);
  // Still exactly one reply, from the member who was asked.
  await expect(page.getByText("Maxine Ops", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/part40\./)).toHaveCount(1);
});

test("regenerating a group reply gives one new reply from one member", async ({ page }) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:who] @Orla hello");
  await expect(page.getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByRole("button", { name: "Regenerate" }).click();
  await expect(page.getByText("Orla Notes here.")).toHaveCount(1, { timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(/ here\.$/)).toHaveCount(1);
});

test("the group stops replying at the hourly cap and says so", async ({ page }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  // The e2e backend allows 6 replies an hour.
  for (let i = 1; i <= 6; i++) {
    await send(page, `[e2e:who] message ${i}`);
    await expect(page.getByText(/ here\.$/)).toHaveCount(i, { timeout: 30_000 });
    await waitForTurnEnd(page);
  }
  await send(page, "[e2e:who] one more");
  await expect(page.getByText(/taking a break/)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText(/ here\.$/)).toHaveCount(6);
  await shot(page, testInfo, "cap");
});

test("a removed member shows as a former member; an empty group says so", async ({ page, request }, testInfo) => {
  await openApp(page);
  await startGroup(page, [NAMES[0], NAMES[1]]);
  await send(page, "[e2e:who] @Orla hi");
  await expect(page.getByText("Orla Notes here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await removeCrew(request, [NAMES[1]]);
  await page.reload();
  await page.getByRole("button", { name: new RegExp(`${NAMES[0]}, ${NAMES[1]}`) }).first().click();
  await expect(page.getByText("A former member")).toBeVisible({ timeout: 15_000 });
  await shot(page, testInfo, "former");
  // Everyone gone: sending explains what happened.
  await removeCrew(request, [NAMES[0]]);
  await page.reload();
  await page.getByRole("button", { name: new RegExp(`${NAMES[0]}, ${NAMES[1]}`) }).first().click();
  await expect(page.getByText("A former member")).toBeVisible({ timeout: 15_000 });
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(1);
  await send(page, "anyone there?");
  await expect(page.getByText(/removed from your crew/)).toBeVisible({ timeout: 30_000 });
  await shot(page, testInfo, "everyone-gone");
});

for (const c of [
  { label: "short window", dark: false, size: { width: 1100, height: 560 } },
  { label: "dark, narrow", dark: true, size: { width: 760, height: 600 } },
]) {
  test(`group chat fits on screen (${c.label})`, async ({ page }, testInfo) => {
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
    await waitForTurnEnd(page);
    await expect(composer(page)).toBeVisible();
    await expectInsideViewport(page, composer(page), "composer");
    await shot(page, testInfo, "thread");
  });
}
