// Real-world cases that broke before or that people hit every day: settings,
// switching theme, losing the engine and getting it back, menus that must stay
// on screen, attaching a file once.
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { composer, expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

test("opens Settings and switches to the dark theme", async ({ page }, testInfo) => {
  await openApp(page);
  await page.getByRole("button", { name: /^Settings/ }).click();
  await page.getByRole("button", { name: /^Appearance/ }).click();
  const dark = page.getByRole("button", { name: "Dark", exact: true }).first();
  await dark.click();
  await expect(dark).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("html")).toHaveClass(/\bdark\b/);
  await shot(page, testInfo, "settings-dark");
  // The choice survives a restart.
  await page.reload();
  await expect(page.locator("html")).toHaveClass(/\bdark\b/);
});

test("tells you when the engine is unreachable, then recovers by itself", async ({ page }, testInfo) => {
  test.setTimeout(75_000); // the app retries before it gives up, on purpose
  await openApp(page);
  // Cut the UI off from its engine, the way a crashed or blocked backend looks.
  const engine = (url: URL) => url.pathname.startsWith("/api/");
  await page.route(engine, (route) => route.abort("connectionrefused"));
  let t = Date.now();
  await send(page, "Are you there?");
  const banner = page.getByText("Running Offline:");
  await expect(banner).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Reconnect" })).toBeVisible();
  // How long a person stares at a dead app before it says so. Shows in the CI log.
  console.log(`offline: banner after ${((Date.now() - t) / 1000).toFixed(1)}s`);
  await shot(page, testInfo, "offline-banner");
  // The engine comes back; nobody presses anything.
  await page.unroute(engine);
  t = Date.now();
  await expect(banner).toBeHidden({ timeout: 30_000 });
  console.log(`offline: recovered by itself after ${((Date.now() - t) / 1000).toFixed(1)}s`);
});

for (const size of [
  { width: 1280, height: 800 },
  { width: 1100, height: 560 }, // a short window: the menu has little room above the composer
]) {
  test(`model menu stays on screen in a ${size.width}x${size.height} window`, async ({ page }, testInfo) => {
    await page.setViewportSize(size);
    await openApp(page);
    // On the start page the composer sits mid-screen.
    await page.getByRole("button", { name: /E2E model/ }).click();
    await expectInsideViewport(page, page.getByRole("listbox"), "Model menu on the start page");
    await shot(page, testInfo, "model-menu-start");
    await page.keyboard.press("Escape");
    // In a chat the composer sits at the bottom, so the menu opens upward.
    await send(page, "hello");
    await expect(page.getByText(REPLIES.hello)).toBeVisible();
    await waitForTurnEnd(page);
    await page.getByRole("button", { name: /E2E model/ }).click();
    await expectInsideViewport(page, page.getByRole("listbox"), "Model menu in a chat");
    await shot(page, testInfo, "model-menu-chat");
  });
}

test("attaching one image shows one attachment", async ({ page }, testInfo) => {
  await openApp(page);
  // A 1x1 PNG.
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64",
  );
  await page.locator('input[type="file"]').first().setInputFiles({ name: "e2e-photo.png", mimeType: "image/png", buffer: png });
  const remove = page.getByRole("button", { name: "Remove e2e-photo.png" });
  await expect(remove).toHaveCount(1);
  // Give a late duplicate (a second upload event) time to show up before counting again.
  await page.waitForTimeout(1000);
  await expect(remove).toHaveCount(1);
  await expect(composer(page)).toBeVisible();
  await shot(page, testInfo, "one-attachment");
});
