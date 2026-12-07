// Action cards (THE-83): the agent puts a button under its reply for a step
// only the person can take, and the press comes back to it. Real UI, real
// backend, fake model; only zWork Cloud's connect calls are stood in for,
// since the test has no cloud account.
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

/** The card saved on the reply to the user message that contains `marker`, as the backend has it. */
async function savedCard(request: APIRequestContext, marker: string) {
  const { chats } = await (await request.get(`${backend}/api/chats`, { headers })).json();
  for (const { id } of chats as { id: string }[]) {
    const chat = await (await request.get(`${backend}/api/chats/${id}`, { headers })).json();
    const messages = (chat.messages ?? []) as { role: string; content: unknown; activities?: { card?: any }[] }[];
    if (!messages.some((m) => m.role === "user" && JSON.stringify(m.content).includes(marker))) continue;
    for (const m of messages) for (const a of m.activities ?? []) if (a.card) return a.card;
  }
  return undefined;
}

/** zWork Cloud's connect link and account list, standing in for a real sign-in. */
async function fakeCloudConnect(page: Page) {
  let signedIn = false;
  await page.route("**/api/composio/connect", async (route) => {
    signedIn = true;
    await route.fulfill({ json: { url: "https://connect.example.com/gmail" } });
  });
  await page.route("**/api/composio/accounts", (route) =>
    route.fulfill({
      json: {
        accounts: signedIn
          ? [{ app: "gmail", status: "ACTIVE", account_id: "acc_1", app_name: "Gmail", icon: "", color: "" }]
          : [],
      },
    }),
  );
  // The sign-in page opens outside the app; note where it would have gone.
  await page.evaluate(() => {
    (window as any).__opened = [];
    window.open = ((url: string) => {
      (window as any).__opened.push(url);
      return null;
    }) as typeof window.open;
  });
}

test("a Connect card connects the app and the agent carries on", async ({ page, request }, testInfo) => {
  test.setTimeout(60_000);
  await openApp(page);
  await fakeCloudConnect(page);
  const marker = `run-${Date.now()}`;
  await send(page, `[e2e:card-connect] Summarize my inbox (${marker})`);

  const card = page.getByRole("group", { name: "Connect Gmail" });
  await expect(card).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  // The reason stays in the answer above the card; the card isn't a step.
  await expect(page.getByText(REPLIES.cardConnectWhy)).toBeVisible();
  await expect(page.getByRole("button", { name: /step/ })).toHaveCount(0);
  await expect(card).toContainText("Not connected yet");
  await shot(page, testInfo, "connect-card");

  // "Not now" is saved, and changing your mind still works.
  await card.getByRole("button", { name: "Not now" }).click();
  await expect(card).toContainText("Not connected");
  await expect(card.getByRole("button", { name: "Not now" })).toHaveCount(0);
  await expect.poll(async () => (await savedCard(request, marker))?.answer).toBe("dismissed");

  await card.getByRole("button", { name: "Connect Gmail" }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__opened)).toEqual(["https://connect.example.com/gmail"]);

  // Once Gmail is connected the chat says so, and the agent hears it from zWork.
  await expect(card).toContainText("Connected", { timeout: 15_000 });
  await expect(page.getByText("Connected Gmail.").last()).toBeVisible();
  await expect(page.getByText(REPLIES.cardConnected)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(card.getByRole("button")).toHaveCount(0);
  await expect.poll(async () => (await savedCard(request, marker))?.answer).toBe("connected");
  await shot(page, testInfo, "connect-card-done");
});

test("a Settings card opens the page it points to", async ({ page, request }, testInfo) => {
  await openApp(page, { dark: true });
  const marker = `run-${Date.now()}`;
  await send(page, `[e2e:card-settings] Use a better model (${marker})`);

  const card = page.getByRole("group", { name: "Open Settings › Models" });
  await expect(card).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(REPLIES.cardSettingsWhy)).toBeVisible();
  await shot(page, testInfo, "settings-card-dark");

  await card.getByRole("button", { name: "Open" }).click();
  // Settings opens on Models, not on its first page.
  await expect(page.getByRole("button", { name: /^Models/ })).toHaveClass(/font-semibold/);
  await expect.poll(async () => (await savedCard(request, marker))?.answer).toBe("opened");
});
