// Real-world cases that broke before or that people hit every day: settings,
// switching theme, losing the engine and getting it back, menus that must stay
// on screen, attaching a file once.
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { composer, expectInsideViewport, openApp, seedHistory, send, shot, waitForTurnEnd } from "./helpers";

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

test("a message sent right after launch uses the selected model", async ({ page }, testInfo) => {
  // Hold the model list back, so the message goes out before the app knows
  // which models there are. It used to go out with no model and come back as
  // "Open Settings".
  await page.route(
    (url) => url.pathname === "/api/providers",
    async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 2_000));
      await route.continue().catch(() => {});
    },
  );
  await openApp(page, { waitForModel: false });
  await expect(page.getByRole("button", { name: /E2E model/ }), "the model list should still be loading").toHaveCount(0);
  await send(page, "Hi, are you there?");
  await expect(page.getByText(REPLIES.hello)).toBeVisible({ timeout: 15_000 });
  await expect(page.getByRole("button", { name: "Open Settings" })).toHaveCount(0);
  await waitForTurnEnd(page);
  await shot(page, testInfo, "early-send");
});

test("a click right after sending lands in the chat, not on the fading start page", async ({ page }, testInfo) => {
  await openApp(page);
  // The usual case: a second chat from the start page. The chat screen is
  // loaded by then, so it shows at once while the start page fades out on top.
  await seedHistory(page);
  // Every frame from Send until the start page is gone: would a click on the
  // chat's composer reach it, and can the fading start page still take focus?
  await page.evaluate(() => {
    const w = window as unknown as { fadeFrames: Array<{ clickReachesChat: boolean; startPageInert: boolean }> };
    w.fadeFrames = [];
    const end = performance.now() + 10_000;
    const sample = () => {
      const boxes = [...document.querySelectorAll("textarea")];
      const start = boxes.find((t) => t.placeholder === "What paperwork can I take off your plate?");
      const chat = boxes.find((t) => t !== start && t.offsetParent !== null);
      if (start && chat) {
        const r = chat.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        w.fadeFrames.push({ clickReachesChat: hit === chat, startPageInert: !!start.closest("[inert]") });
      }
      if (performance.now() < end) requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });
  await send(page, "One more thing");
  await expect(page.getByText(REPLIES.hello).last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  const frames: Array<{ clickReachesChat: boolean; startPageInert: boolean }> = await page.evaluate(
    () => (window as unknown as { fadeFrames: Array<{ clickReachesChat: boolean; startPageInert: boolean }> }).fadeFrames,
  );
  console.log(`start page fade: ${frames.length} frames with both screens on the page`);
  expect(frames.length, "the chat should show while the start page is still fading").toBeGreaterThan(0);
  expect(frames.filter((f) => !f.clickReachesChat).length, "frames where a click on the chat's composer hit the start page").toBe(0);
  expect(frames.filter((f) => !f.startPageInert).length, "frames where the fading start page could still take focus").toBe(0);
  await shot(page, testInfo, "second-chat");
});

test("tells you when the engine is unreachable, then recovers by itself", async ({ page }, testInfo) => {
  await openApp(page);
  // Cut the UI off from its engine, the way a crashed or blocked backend looks.
  const engine = (url: URL) => url.pathname.startsWith("/api/");
  await page.route(engine, (route) => route.abort("connectionrefused"));
  let t = Date.now();
  await send(page, "Are you there?");
  const banner = page.getByText("Running Offline:");
  // It used to wait for every retry first (about 16 s). A person should know within a few seconds.
  await expect(banner).toBeVisible({ timeout: 5_000 });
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
