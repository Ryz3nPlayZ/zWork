// Dictation in the composer, on the computer's own speech model. Chromium's
// fake microphone (a beeping tone) stands in for a person talking, and the
// backend's ZWORK_FAKE_TRANSCRIPT (set in engine.mjs) stands in for whisper, so
// the flow is real from the mic button to the text in the box: the recording is
// resampled, sent to the backend, written down, and tidied with word fixes.
import { mkdirSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, shot } from "./helpers";

test.use({
  launchOptions: { args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"] },
  permissions: ["microphone"],
});

const HEARD = "We agreed to move the launch to Friday. Sam will send the deck by Wednesday.";
const qaDir = new URL("../../qa-shots/dictation/", import.meta.url).pathname;

/** Screenshot into the report and into qa-shots/dictation/ for a person to look at. */
async function snap(page: Page, info: TestInfo, name: string) {
  await shot(page, info, name);
  mkdirSync(qaDir, { recursive: true });
  await page.screenshot({ path: `${qaDir}${name}.png` });
}

/** No contrast or naming problems in the composer and its notices (the rest of the window has its own tests). */
async function expectAccessible(page: Page) {
  await page.evaluate(() => {
    let el = document.querySelector("textarea")?.parentElement;
    while (el && !el.querySelector("[aria-label^='Dictate'], button[title^='Stop listening']")) el = el.parentElement;
    el?.setAttribute("data-e2e-composer", "");
  });
  const result = await new AxeBuilder({ page })
    .include("[data-e2e-composer], [role=alert], [role=status]")
    .withTags(["wcag2a", "wcag2aa"])
    .analyze();
  const found = result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
  expect(found).toEqual([]);
}

const mic = (page: Page) => page.getByRole("button", { name: /^Dictate/ });
const done = (page: Page) => page.getByRole("button", { name: "Done" });

test("tap to start, tap again to stop: the words land in the box, tidied and fixed", async ({ page }, info) => {
  await openApp(page);
  await page.evaluate(() => localStorage.setItem("zwork.dictation.fixes", "Sam -> Samira\nnot a fix"));
  await composer(page).fill("Note for later:");

  await mic(page).click();
  await expect(done(page)).toBeVisible();
  await expect(composer(page)).toBeFocused();
  // a couple of seconds of "speech" from the fake microphone
  await page.waitForTimeout(2000);
  await snap(page, info, "listening-light");
  await done(page).click();

  await expect(composer(page)).toHaveValue(`Note for later: ${HEARD.replace("Sam ", "Samira ")}`, { timeout: 30_000 });
  await expect(mic(page)).toBeVisible();
  await snap(page, info, "written-light");

  // A second dictation adds to what's there; Esc stops it like Done.
  await mic(page).click();
  await page.waitForTimeout(1500);
  await page.keyboard.press("Escape");
  await expect(composer(page)).toHaveValue(new RegExp(`Wednesday\\. We agreed.*Wednesday\\.$`), { timeout: 30_000 });
  await expect(mic(page)).toBeVisible();
  await expectAccessible(page);
});

test("hold to talk: letting go stops and writes", async ({ page }, info) => {
  await openApp(page);
  const box = (await mic(page).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await expect(done(page)).toBeVisible();
  await page.waitForTimeout(2000);
  await snap(page, info, "holding-light");
  await page.mouse.up();
  await expect(composer(page)).toHaveValue(HEARD, { timeout: 30_000 });
  // The release didn't also count as a tap that starts again.
  await expect(mic(page)).toBeVisible();
  await expect(done(page)).toHaveCount(0);
});

test("dark, short window: dictation fits and reads", async ({ page }, info) => {
  await page.setViewportSize({ width: 900, height: 520 });
  await openApp(page, { dark: true });
  await mic(page).click();
  await expect(done(page)).toBeVisible();
  await expectInsideViewport(page, done(page), "the Done button");
  await page.waitForTimeout(2000);
  await snap(page, info, "listening-dark-short");
  await done(page).click();
  await expect(composer(page)).toHaveValue(HEARD, { timeout: 30_000 });
  await snap(page, info, "written-dark-short");
  await expectAccessible(page);
});

test("a refused microphone says how to fix it, and writes nothing", async ({ page }, info) => {
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException("denied", "NotAllowedError"));
  });
  await openApp(page, { dark: true });
  await mic(page).click();
  await expect(page.getByRole("alert")).toContainText("zWork can't hear you");
  await expect(mic(page)).toBeVisible();
  await expect(composer(page)).toHaveValue("");
  await snap(page, info, "mic-refused-dark");
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("before the speech model is on the computer, the mic says it's getting ready", async ({ page }, info) => {
  // No browser recognizer to fall back on, as in the Linux app.
  await page.addInitScript(() => {
    delete (window as any).webkitSpeechRecognition;
    delete (window as any).SpeechRecognition;
  });
  const mb = 1024 * 1024;
  await page.route("**/api/dictation/status", (r) =>
    r.fulfill({ json: { ready: false, bytes: 0, download: { active: true, done: 50 * mb, total: 190 * mb, error: null } } }),
  );
  await page.route("**/api/dictation/warm", (r) => r.fulfill({ json: { ok: true, ready: false } }));
  await openApp(page);
  await mic(page).click();
  await expect(page.getByRole("status").filter({ hasText: "downloading the speech model" })).toContainText("26%");
  await expect(done(page)).toHaveCount(0);
  await snap(page, info, "model-downloading-light");
});
