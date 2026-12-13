// Settings → Computer access and Home say when the Chrome extension is older
// than the app. The bridge status route is mocked: a real extension needs Chrome.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

async function mockBridge(page: Page) {
  const state = { connected: true, outdated: true };
  await page.route(
    (url) => url.pathname === "/api/browser-bridge/status",
    (route) => route.fulfill({ json: { ...state, paired: true, version: state.outdated ? "0.4.0" : "0.8.1", app_version: "0.8.1" } }),
  );
  return state;
}

async function openComputerAccess(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: /^Computer access/ }).first().click();
}

for (const dark of [false, true]) {
  test(`flags an old Chrome extension until it's reloaded (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const bridge = await mockBridge(page);
    await openApp(page, { dark });
    // A small window: the note must wrap, not run off the side. (Narrower than
    // 1024px is the Settings layout fix in PR 351.)
    await page.setViewportSize({ width: 1040, height: 600 });
    await openComputerAccess(page);

    const note = page.getByText("The zWork extension in Chrome is older than this app");
    await expect(page.getByText("Out of date", { exact: true })).toBeVisible();
    await expect(note).toBeVisible();
    await expect(note).toContainText("(it's 0.4.0, zWork is 0.8.1)");
    // Reloading only helps when Chrome loaded the copy zWork keeps up to date: say what to do otherwise.
    await expect(note).toContainText("Click Remove on zWork there");
    // No real file manager in a test: the folder route and the reveal are mocked.
    await page.route((u) => u.pathname === "/api/extension/folder", (route) => route.fulfill({ json: { extension_dir: "/zwork/chrome-extension" } }));
    const revealed = page.waitForRequest((r) => new URL(r.url()).pathname === "/api/files/open");
    await page.route((u) => u.pathname === "/api/files/open", (route) => route.fulfill({ json: { ok: true, path: "/zwork/chrome-extension", revealed: true } }));
    await page.getByRole("button", { name: "Show the folder" }).click();
    expect((await revealed).postDataJSON()).toEqual({ path: "/zwork/chrome-extension", reveal: true });
    await expect(page.getByText("Version 0.4.0", { exact: true })).toBeVisible();
    await note.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, note, "out-of-date note");
    await shot(page, testInfo, `extension-outdated-${dark ? "dark" : "light"}`);

    // The user reloads the extension in Chrome; Settings catches up on its next check.
    bridge.outdated = false;
    await expect(page.getByText("Connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(note).toHaveCount(0);
    await expect(page.getByText("Version 0.8.1", { exact: true })).toBeVisible();

    // Disconnected: no note about versions, just the way to connect.
    bridge.connected = false;
    await expect(page.getByText("Not connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(note).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Connect Chrome" })).toBeVisible();
  });
}

for (const dark of [false, true]) {
  test(`Home says when the Chrome extension is out of date (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const bridge = await mockBridge(page);
    await openApp(page, { dark });
    // Short, narrow window: the card must wrap and stay on screen.
    await page.setViewportSize({ width: 760, height: 520 });

    const card = page.getByTestId("extension-outdated-card");
    await expect(card).toBeVisible();
    await expect(card).toContainText("Your Chrome extension is out of date");
    await expect(card).toContainText("It's 0.4.0, zWork is 0.8.1.");
    await expect(card).toContainText("Reloading it may not be enough. Tap Show me how for the steps.");
    await card.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, card, "out-of-date card");
    await shot(page, testInfo, `extension-outdated-home-${dark ? "dark" : "light"}`);

    // The button takes you to the steps in Settings.
    await card.getByRole("button", { name: "Show me how" }).click();
    await expect(page.getByText("The zWork extension in Chrome is older than this app")).toBeVisible();
    await page.keyboard.press("Escape");

    // Once it's reloaded in Chrome, Home drops the card on the next check
    // (switching back to the window triggers one).
    bridge.outdated = false;
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(card).toHaveCount(0);
  });
}

test("a backend that can't answer the extension check logs one error, not one per check", async ({ page }) => {
  const logged: string[] = [];
  page.on("console", (m) => m.text().includes("Failed to check browser bridge") && logged.push(m.text()));
  await page.route((url) => url.pathname === "/api/browser-bridge/status", (route) => route.fulfill({ status: 500, body: "down" }));
  await openApp(page);
  for (let i = 0; i < 3; i++) {
    await page.evaluate(() => window.dispatchEvent(new Event("focus"))); // each focus runs the check again
    await page.waitForTimeout(300);
  }
  await expect(page.getByTestId("extension-outdated-card")).toHaveCount(0);
  expect(logged.length).toBeLessThanOrEqual(1);
});
