// OpenCode on this computer answers a chat (fake-opencode.mjs stands in for it).
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const set = (request: APIRequestContext, data: { on?: boolean; model?: string }) =>
  request.put(`${backend}/api/other-apps/opencode`, { headers, data });

async function pickOpenCode(page: Page) {
  // While the start page fades out there are two message boxes, each with this button.
  await expect(page.getByTitle("E2E model")).toHaveCount(1);
  await page.getByTitle("E2E model").click();
  await page.getByRole("button", { name: /Your models/ }).click();
  await page.getByRole("option", { name: /^OpenCode/ }).click();
  await expect(page.getByTitle("OpenCode", { exact: true })).toBeVisible();
}

/** Closes and opens the app, then the chat, which still has OpenCode picked. */
async function reopen(page: Page, chat: string) {
  await page.reload();
  await page.getByRole("button", { name: chat }).first().click();
  // The chat is open, so the start page (which has this button too) is on its way out.
  await expect(page.getByRole("button", { name: "Export" })).toBeVisible();
  await expect(page.getByTitle("OpenCode", { exact: true })).toHaveCount(1);
}

const openModels = async (page: Page) => {
  await openSettings(page);
  await page.getByRole("button", { name: /^Models/ }).click();
};

test.afterEach(async ({ request }) => {
  await set(request, { on: false, model: "" });
  await request.put(`${backend}/api/settings`, { headers, data: { default_model: "e2e" } });
});

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 720, height: 560 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`switch OpenCode on, choose its model and talk to it (${label})`, async ({ page }, testInfo) => {
    await page.setViewportSize(size);
    await openApp(page, { dark });
    await openModels(page);
    const card = page.getByRole("region", { name: "Use OpenCode" });
    const toggle = card.getByRole("switch", { name: "Use OpenCode" });
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect(card.getByRole("combobox")).toHaveCount(0);
    await toggle.click();
    await card.getByRole("combobox", { name: "OpenCode model" }).selectOption({ label: "Careful" });
    await card.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, card.getByRole("combobox"), "the model choice");
    await shot(page, testInfo, `opencode-settings-${dark ? "dark" : "light"}`);
    const axe = await new AxeBuilder({ page }).include('[aria-label="Use OpenCode"]').analyze();
    expect(axe.violations).toEqual([]);

    await page.getByRole("button", { name: "Back to chat" }).click();
    await pickOpenCode(page);
    // Its model thinks as hard as OpenCode says: no Effort here.
    await page.getByTitle("OpenCode", { exact: true }).click();
    await expect(page.getByRole("option", { name: /^OpenCode/ })).toHaveAttribute("aria-selected", "true");
    await expect(page.getByRole("radiogroup", { name: "Effort" })).toHaveCount(0);
    const menu = page.getByRole("listbox");
    await menu.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
    await expectInsideViewport(page, menu, "the model menu");
    await shot(page, testInfo, `opencode-menu-${dark ? "dark" : "light"}`);
    await page.keyboard.press("Escape");

    await send(page, "hello");
    await expect(page.getByText("OpenCode (free/careful, build) heard: hello.")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    // The next message goes on in the same conversation, also after a reload.
    await reopen(page, "hello");
    await send(page, "and again");
    await expect(page.getByText("heard: and again. I remember this chat.")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
  });
}

test("a risky step asks first, and yes or no is respected", async ({ page, request }, testInfo) => {
  await set(request, { on: true });
  await openApp(page);
  await pickOpenCode(page);
  await send(page, "[oc:step] look");
  await page.getByRole("button", { name: "Allow", exact: true }).waitFor({ timeout: 30_000 });
  await shot(page, testInfo, "opencode-asks");
  await page.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(page.getByText("It says from-opencode.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByRole("button", { name: /1 step/ }).click();
  await expect(page.getByText(/Ran a command: echo from-opencode/)).toBeVisible();
  await shot(page, testInfo, "opencode-step");

  await send(page, "[oc:step] once more");
  await page.getByRole("button", { name: "Don't allow", exact: true }).click({ timeout: 30_000 });
  await expect(page.getByText("All right, I left it alone.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
});

test("reload while it answers, a message sent meanwhile, and Stop", async ({ page, request }) => {
  test.setTimeout(90_000);
  await set(request, { on: true });
  await openApp(page);
  await pickOpenCode(page);
  await send(page, "[oc:slow] count");
  await expect(page.getByText(/part3\./)).toBeVisible({ timeout: 30_000 });
  await reopen(page, "[oc:slow] count");
  await expect(page.getByText(/part12\./)).toBeVisible({ timeout: 30_000 });
  // Queued while it is busy: answered by the same OpenCode right after.
  await composer(page).fill("and then?");
  await composer(page).press("Enter");
  await expect(page.getByText(/heard: and then\?\. I remember this chat\./)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText(/part40\./)).toBeVisible();
  await waitForTurnEnd(page);

  await send(page, "[oc:slow] again");
  await expect(page.getByText(/part2\./).last()).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await waitForTurnEnd(page);
  // After a stop it starts fresh and is told what was said before.
  await send(page, "still there?");
  await expect(page.getByText(/heard: still there\?\. I was told what came before\./)).toBeVisible({ timeout: 30_000 });
});

test("says plainly when OpenCode can't answer", async ({ page, request }, testInfo) => {
  await set(request, { on: true });
  await openApp(page);
  await pickOpenCode(page);
  await send(page, "[oc:signed-out] hi");
  await expect(page.getByText(/OpenCode isn't signed in\. Open OpenCode, sign in there/).first()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await shot(page, testInfo, "opencode-signed-out");
  // Switched off elsewhere while this window still has it picked.
  await set(request, { on: false });
  await send(page, "hello?");
  await expect(page.getByText(/OpenCode is switched off in Settings/).first()).toBeVisible({ timeout: 30_000 });
});

test("people without OpenCode don't see it, and a removed one says so", async ({ page }) => {
  let app = { id: "opencode", name: "OpenCode", installed: false, on: false, model: "" };
  await page.route("**/api/other-apps", (route) => route.fulfill({ json: { apps: [app] } }));
  await openApp(page);
  await openModels(page);
  await expect(page.getByRole("heading", { name: "Models", level: 2 })).toBeVisible();
  await expect(page.getByText("Use OpenCode")).toHaveCount(0);
  app = { ...app, on: true };
  await page.reload();
  await openModels(page);
  await expect(page.getByText("zWork can't find OpenCode on this computer any more.")).toBeVisible();
});
