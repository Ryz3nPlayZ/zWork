// Settings → Computer access says when the Chrome extension is older than the
// app. The bridge status route is mocked: a real extension needs Chrome.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

async function mockBridge(page: Page) {
  const state = { connected: true, outdated: true };
  await page.route(
    (url) => url.pathname === "/api/browser-bridge/status",
    (route) => route.fulfill({ json: { ...state, paired: true, version: state.outdated ? "0.4.0" : "0.8.1" } }),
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
    await note.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, note, "out-of-date note");
    await shot(page, testInfo, `extension-outdated-${dark ? "dark" : "light"}`);

    // The user reloads the extension in Chrome; Settings catches up on its next check.
    bridge.outdated = false;
    await expect(page.getByText("Connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(note).toHaveCount(0);

    // Disconnected: no note about versions, just the way to connect.
    bridge.connected = false;
    await expect(page.getByText("Not connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(note).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Connect Chrome" })).toBeVisible();
  });
}
