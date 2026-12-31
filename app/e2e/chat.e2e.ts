// The core loop a person relies on: ask, see the answer stream in, let zWork
// use a tool, get a file back. Real UI + real backend, fake model.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

test.beforeEach(async ({ page }) => {
  await openApp(page);
});

test("sends a message and shows the streamed reply", async ({ page }, testInfo) => {
  await send(page, "Hi there, are you working?");
  // .last(): the text also shows as the chat's title in the sidebar and header.
  await expect(page.getByText("Hi there, are you working?").last()).toBeVisible();
  await expect(page.getByText(REPLIES.hello)).toBeVisible();
  await waitForTurnEnd(page);
  // The composer is ready for the next message.
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeVisible();
  await shot(page, testInfo, "chat-reply");
});

test("runs a tool and reports what it found", async ({ page }, testInfo) => {
  await send(page, "[e2e:tool] Check the command works.");
  // The final answer only arrives after the tool ran and its result went back to the model.
  await expect(page.getByText(REPLIES.toolDone)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  // The step list collapses to a summary; opening it shows what ran.
  const steps = page.getByRole("button", { name: /1 step/ });
  await expect(steps).toBeVisible();
  await steps.click();
  await expect(page.getByText(/Ran a command: echo e2e-tool-ok/)).toBeVisible();
  await shot(page, testInfo, "tool-steps-open");
});

test("the next message still has the earlier tool call and its result", async ({ page }, testInfo) => {
  await send(page, "[e2e:tool] Check the command works.");
  await expect(page.getByText(REPLIES.toolDone)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await send(page, "[e2e:recall] What did that command print?");
  await expect(page.getByText(REPLIES.recalled)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await shot(page, testInfo, "tool-recall");
});

test("writes a file and offers it as a chip", async ({ page }, testInfo) => {
  await send(page, "[e2e:file] Save a short report.");
  // The chip only appears when the backend confirms the file exists.
  const chip = page.getByTitle("Open e2e-report.md");
  await expect(chip).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Show e2e-report.md in folder" })).toBeAttached();
  await waitForTurnEnd(page);
  await shot(page, testInfo, "file-chip");
});

test("lays out a long answer with a list, table and code", async ({ page }, testInfo) => {
  await send(page, "[e2e:long] Give me the plan.");
  await expect(page.getByText("That is the end of the long answer.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByRole("heading", { name: "Plan" })).toBeVisible();
  await expect(page.getByRole("table")).toBeVisible();
  await expect(page.getByText("console.log('e2e code block');")).toBeVisible();
  // Nothing in the chat should push the page sideways.
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow, "page scrolls sideways").toBeLessThanOrEqual(0);
  await shot(page, testInfo, "long-answer");
});

test("program code is readable at once, and nothing moves when its colors arrive", async ({ page }) => {
  // The colors load with the first code block. Hold them back for a moment.
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  await page.route("**/CodeColors*", async (route) => {
    await held;
    await route.continue();
  });
  await send(page, "[e2e:long] Give me the plan.");
  const code = page.locator("pre", { hasText: "console.log('e2e code block');" });
  await expect(code).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(code.locator("span")).toHaveCount(0);
  const plain = await code.boundingBox();
  release();
  await expect(code.locator("span").first()).toBeVisible();
  const colored = await code.boundingBox();
  expect(colored!.height).toBeCloseTo(plain!.height, 0);
  expect(colored!.width).toBeCloseTo(plain!.width, 0);
});

test("a model error reads as plain words, and the next message still works", async ({ page }, testInfo) => {
  await send(page, "[e2e:bad-request] Summarise this.");
  const banner = page.getByText(/couldn't handle this message/);
  await expect(banner).toBeVisible({ timeout: 30_000 });
  // None of the provider's raw reply reaches the person.
  const text = (await banner.textContent()) ?? "";
  expect(text).not.toMatch(/[{}]|\b400\b|invalid_request|tool_use/);
  await waitForTurnEnd(page);
  // Readable in light and dark, on the theme's own error color.
  for (const theme of ["light", "dark"]) {
    await page.evaluate((dark) => document.documentElement.classList.toggle("dark", dark), theme === "dark");
    const box = banner.locator("xpath=..");
    await expect(box).toHaveCSS("background-color", theme === "dark" ? "rgba(248, 113, 113, 0.1)" : "rgba(239, 68, 68, 0.1)");
    await box.evaluate((el) => el.setAttribute("data-e2e", "error-box"));
    const { violations } = await new AxeBuilder({ page }).include("[data-e2e=error-box]").withRules(["color-contrast"]).analyze();
    expect(violations.map((v) => v.nodes.map((n) => n.failureSummary))).toEqual([]);
    await shot(page, testInfo, `plain-model-error-${theme}`);
  }
  await page.evaluate(() => document.documentElement.classList.remove("dark"));
  // A failed reply does not leave the chat stuck.
  await send(page, "Are you there now?");
  await expect(page.getByText(REPLIES.hello)).toBeVisible({ timeout: 30_000 });
});

// The owner's case: every provider behind zWork's router says the model is
// gone. Before, zWork retried for 15 seconds and then said only "ran into a
// problem". Now it says what broke, whose side it's on, and what to do.
test("a model zWork can't reach says so at once, without blaming the person", async ({ page }, testInfo) => {
  const started = Date.now();
  await send(page, "[e2e:router-model-gone] Make a widget for my Home page: stock chart for nvidia");
  const banner = page.getByText(/isn't available right now/);
  await expect(banner).toBeVisible({ timeout: 30_000 });
  expect(Date.now() - started, "retried a request that can't succeed").toBeLessThan(8_000);
  const text = (await banner.textContent()) ?? "";
  expect(text).toContain("Settings → Models");
  expect(text).not.toMatch(/[{}]|\b40[0-9]\b|router|endpoint|internet|your key/i);
  await waitForTurnEnd(page);
  await shot(page, testInfo, "router-model-gone");
});

test("the model-gone message fits a short window in dark mode", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 900, height: 560 });
  await page.evaluate(() => localStorage.setItem("zwork.theme", "dark"));
  await page.reload();
  await expect(page.locator("html.dark")).toBeAttached();
  await send(page, "[e2e:router-model-gone] Make a widget for my Home page: stock chart for nvidia");
  const banner = page.getByText(/isn't available right now/);
  await expect(banner).toBeVisible({ timeout: 30_000 });
  await expect(banner).toBeInViewport();
  await waitForTurnEnd(page);
  await shot(page, testInfo, "router-model-gone-dark-short");
});
