// Turning on desktop control on a Mac (Settings → Computer access). The
// backend's permission routes are mocked (the real ones talk to macOS), and the
// page is told it runs on a Mac so this runs on any machine.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, openSettings, shot } from "./helpers";

type Status = {
  driver_ok: boolean;
  accessibility: boolean;
  screen_recording: boolean;
  error?: string;
  old_driver?: boolean;
};

/** Mocks the status and grant routes; `grant` decides what one ask changes. */
async function mockDesktop(page: Page, initial: Status, grant: (s: Status) => Status) {
  const state = { status: { ...initial }, grants: 0 };
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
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
  await openSettings(page);
  await page.getByRole("button", { name: /^Computer access/ }).first().click();
  await expect(page.getByTestId("desktop-control")).toBeVisible();
  return page.getByTestId("desktop-control");
}

const badge = (card: ReturnType<Page["getByTestId"]>, step: string, text: string) =>
  card.locator(`[data-step="${step}"]`).getByText(text, { exact: true });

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
  const card = await openComputerAccess(page);

  // One button, on the first step. The second says when it comes, instead of a faded button.
  const apps = card.getByRole("button", { name: "Turn on: Control your apps" });
  await expect(apps).toBeEnabled();
  await expect(card.getByRole("button")).toHaveCount(1);
  await expect(card.locator('[data-step="screen_recording"]').getByText("After step 1")).toBeVisible();
  await expect(badge(card, "accessibility", "Off")).toBeVisible();
  await expect(badge(card, "screen_recording", "Off")).toBeVisible();
  await shot(page, testInfo, "desktop-control-start");

  // Asked once; macOS won't ask twice, so the button now opens System Settings
  // and says which switch to turn on.
  await apps.click();
  await expect(badge(card, "accessibility", "Waiting for you")).toBeVisible();
  // The hint steers away from the old "CuaDriver" row people kept switching on instead.
  await expect(
    card.getByText('In System Settings, switch on zWork Desktop Control, not an older "CuaDriver" entry. zWork notices by itself.'),
  ).toBeVisible();
  const openPane = card.getByRole("button", { name: "Open System Settings for control your apps" });
  await openPane.click();
  expect(mock.grants, "a second click must not ask macOS again").toBe(1);
  await shot(page, testInfo, "desktop-control-asked");

  // The user switches it on in System Settings; zWork notices without a restart.
  mock.status = { ...mock.status, accessibility: true };
  await expect(badge(card, "accessibility", "On")).toBeVisible({ timeout: 5_000 });
  const screen = card.getByRole("button", { name: "Turn on: See your screen" });
  await expect(screen).toBeEnabled();

  // Both on: the whole section folds into one line.
  await screen.click();
  await expect(card.getByText("Desktop control is on", { exact: true })).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(0);
  await expect(card.locator("[data-step]")).toHaveCount(0);
  expect(mock.grants).toBe(2);
  await shot(page, testInfo, "desktop-control-done");
});

test("remembers it already asked, so the next visit goes straight to System Settings", async ({ page }) => {
  await mockDesktop(page, { driver_ok: true, accessibility: false, screen_recording: false }, (s) => s);
  await openApp(page);
  let card = await openComputerAccess(page);
  await card.getByRole("button", { name: "Turn on: Control your apps" }).click();
  await expect(card.getByRole("button", { name: "Open System Settings for control your apps" })).toBeVisible();
  await page.reload();
  card = await openComputerAccess(page);
  await expect(card.getByRole("button", { name: "Open System Settings for control your apps" })).toBeVisible();
  await expect(badge(card, "accessibility", "Waiting for you")).toBeVisible();
});

test("explains when this copy of zWork has no desktop control", async ({ page }, testInfo) => {
  const mock = await mockDesktop(page, { driver_ok: false, accessibility: false, screen_recording: false }, (s) => s);
  await openApp(page);
  const card = await openComputerAccess(page);
  await expect(card.getByText(/Desktop control isn't included in this copy of zWork/)).toBeVisible();
  await expect(card.getByRole("button")).toHaveCount(0);
  await expect(card.getByTestId("old-cuadriver-note")).toHaveCount(0);
  expect(mock.grants).toBe(0);
  await shot(page, testInfo, "desktop-control-missing");
});

test("says it couldn't check, instead of Off, when macOS doesn't answer, and recovers", async ({ page }, testInfo) => {
  const mock = await mockDesktop(
    page,
    { driver_ok: true, accessibility: false, screen_recording: false, error: "no answer within 10s" },
    (s) => s,
  );
  await openApp(page);
  const card = await openComputerAccess(page);
  await expect(badge(card, "accessibility", "Couldn't check")).toBeVisible();
  await expect(badge(card, "accessibility", "Off")).toHaveCount(0);
  await shot(page, testInfo, "desktop-control-couldnt-check");
  // The next read works: the true state shows up by itself.
  mock.status = { driver_ok: true, accessibility: true, screen_recording: false };
  await expect(badge(card, "accessibility", "On")).toBeVisible({ timeout: 5_000 });
  await expect(badge(card, "screen_recording", "Off")).toBeVisible();
});

for (const dark of [false, true]) {
  test(`with everything set up, the page is a few calm lines (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await mockDesktop(page, { driver_ok: true, accessibility: true, screen_recording: true }, (s) => s);
    await page.route(
      (url) => url.pathname === "/api/browser-bridge/status",
      (route) => route.fulfill({ json: { connected: true, outdated: false, paired: true, version: "0.8.2", app_version: "0.8.2", update: null } }),
    );
    await openApp(page, { dark });
    await page.setViewportSize({ width: 1100, height: 560 });
    const card = await openComputerAccess(page);
    await expect(card.getByText("Desktop control is on", { exact: true })).toBeVisible();
    await expect(card.getByTestId("old-cuadriver-note")).toBeVisible();
    await expect(page.getByText("Connected", { exact: true })).toBeVisible();
    // The only control left is the Safety switch.
    await expect(page.getByRole("switch", { name: "Skip the check before risky actions" })).toBeVisible();
    await shot(page, testInfo, `computer-access-calm-${dark ? "dark" : "light"}`);
  });
}

// THE-148: a Mac that already gave /Applications/CuaDriver.app both permissions
// still gets asked, because the grants belong to that app, not to zWork's own
// helper. The setup says so in one line, and only while something is left to do.
for (const dark of [false, true]) {
  test(`explains why macOS asks again when an old CuaDriver app is installed (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const mock = await mockDesktop(
      page,
      { driver_ok: true, accessibility: false, screen_recording: false, old_driver: true },
      (s) => (s.accessibility ? { ...s, screen_recording: true } : { ...s, accessibility: true }),
    );
    await openApp(page, { dark });
    await page.setViewportSize({ width: 1100, height: 560 });
    const card = await openComputerAccess(page);
    const note = card.getByTestId("old-driver-reask");
    await expect(note).toHaveText(
      "zWork now has its own helper, zWork Desktop Control, so macOS asks one more time, even if you allowed CuaDriver before.",
    );
    // Above the steps, so it is read before the first Turn on.
    const noteBox = (await note.boundingBox())!;
    const stepBox = (await card.locator('[data-step="accessibility"]').boundingBox())!;
    expect(noteBox.y).toBeLessThan(stepBox.y);
    await shot(page, testInfo, `desktop-control-old-driver-${dark ? "dark" : "light"}`);

    // Once both are on, the explanation has done its job and goes away.
    await card.getByRole("button", { name: "Turn on: Control your apps" }).click();
    await card.getByRole("button", { name: "Turn on: See your screen" }).click();
    await expect(card.getByText("Desktop control is on", { exact: true })).toBeVisible();
    await expect(note).toHaveCount(0);
    expect(mock.grants).toBe(2);
  });
}

test("says nothing about an old CuaDriver app when there is none", async ({ page }) => {
  await mockDesktop(page, { driver_ok: true, accessibility: false, screen_recording: false, old_driver: false }, (s) => s);
  await openApp(page);
  const card = await openComputerAccess(page);
  await expect(card.locator('[data-step="accessibility"]')).toBeVisible();
  await expect(card.getByTestId("old-driver-reask")).toHaveCount(0);
});
