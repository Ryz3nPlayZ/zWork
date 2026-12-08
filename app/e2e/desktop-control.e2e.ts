// Turning on desktop control on a Mac (Settings → Computer access). The
// backend's permission routes are mocked: the real ones talk to macOS.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

type Status = { driver_ok: boolean; accessibility: boolean; screen_recording: boolean };

/** Mocks the status and grant routes; `grant` decides what one ask changes. */
async function mockDesktop(page: Page, initial: Status, grant: (s: Status) => Status) {
  const state = { status: { ...initial }, grants: 0 };
  await page.route(
    (url) => url.pathname === "/api/desktop/status",
    (route) => route.fulfill({ json: state.status }),
  );
  await page.route(
    (url) => url.pathname === "/api/desktop/permissions/grant",
    (route) => {
      state.grants += 1;
      state.status = grant(state.status);
      return route.fulfill({ json: state.status });
    },
  );
  return state;
}

async function openComputerAccess(page: Page) {
  // Settings lives in the account menu at the bottom of the sidebar.
  await page.locator('button[aria-haspopup="menu"]', { hasText: "Local Dev" }).click();
  await page.getByRole("menuitem", { name: /^Settings/ }).click();
  await page.getByRole("button", { name: /^Computer access/ }).first().click();
  await expect(page.getByTestId("desktop-control")).toBeVisible();
}

test.skip(process.platform !== "darwin", "desktop-control permissions only exist on macOS");

test("turns on desktop control one step at a time, and notices a grant made in System Settings", async ({ page }, testInfo) => {
  // The first ask shows macOS's prompt but the user doesn't switch it on yet.
  const mock = await mockDesktop(
    page,
    { driver_ok: true, accessibility: false, screen_recording: false },
    (s) => (s.accessibility ? { ...s, screen_recording: true } : s),
  );
  await openApp(page, { dark: true });
  // A short window: the steps must still fit and work.
  await page.setViewportSize({ width: 1280, height: 560 });
  await openComputerAccess(page);
  const card = page.getByTestId("desktop-control");

  // Only the first step can be started.
  const apps = card.getByRole("button", { name: "Turn on: Control your apps" });
  const screen = card.getByRole("button", { name: "Turn on: See your screen" });
  await expect(apps).toBeEnabled();
  await expect(screen).toBeDisabled();
  await shot(page, testInfo, "desktop-control-start");

  // Asking once; macOS won't ask twice, so the button now opens System Settings
  // and says which switch to turn on.
  await apps.click();
  await expect(card.getByText("In System Settings, switch on zWork Desktop Control.")).toBeVisible();
  const openPane = card.getByRole("button", { name: "Open System Settings for control your apps" });
  await expect(openPane).toBeVisible();
  await openPane.click();
  expect(mock.grants, "a second click must not ask macOS again").toBe(1);
  await shot(page, testInfo, "desktop-control-asked");

  // The user switches it on in System Settings; zWork notices without a restart.
  mock.status = { ...mock.status, accessibility: true };
  await expect(card.locator('[data-step="accessibility"]').getByText("On", { exact: true })).toBeVisible({ timeout: 5_000 });
  await expect(screen).toBeEnabled();

  await screen.click();
  await expect(card.locator('[data-step="screen_recording"]').getByText("On", { exact: true })).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(mock.grants).toBe(2);
  await shot(page, testInfo, "desktop-control-done");
});

test("explains when this copy of zWork has no desktop control", async ({ page }, testInfo) => {
  const mock = await mockDesktop(page, { driver_ok: false, accessibility: false, screen_recording: false }, (s) => s);
  await openApp(page);
  await openComputerAccess(page);
  const card = page.getByTestId("desktop-control");
  await expect(card.getByText(/Desktop control isn't included in this copy of zWork/)).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(mock.grants).toBe(0);
  await shot(page, testInfo, "desktop-control-missing");
});
