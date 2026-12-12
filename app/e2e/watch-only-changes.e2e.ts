// A scheduled task can be told to speak up only when something changed
// (THE-123): the switch saves, comes back on edit, and can be turned off.
import { expect, test } from "./test";
import type { Locator } from "@playwright/test";
import { openApp, shot } from "./helpers";

/** Let the switch finish its color fade and thumb slide, so the shot shows where it lands. */
const settled = (el: Locator) =>
  el.evaluate((node) => Promise.all(node.getAnimations({ subtree: true }).map((a) => a.finished)));

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

test("Only tell me when something changed: saved, shown again on edit, and turned off", async ({ page, request }, testInfo) => {
  const title = `Lisbon flight price ${Date.now()}`;
  await openApp(page, { waitForModel: false });
  await page.getByRole("button", { name: "Scheduled", exact: true }).first().click();
  await page.getByLabel("Describe a task").fill("Check the price of the Lisbon flight on 14 March and tell me if it drops below €400.");
  await page.getByRole("button", { name: "Set up this task" }).click();

  const dialog = page.getByRole("dialog", { name: "New scheduled task" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Task name").fill(title);
  const watch = dialog.getByRole("switch", { name: "Only tell me when something changed" });
  await expect(watch).toHaveAttribute("aria-checked", "false");
  await expect(dialog.getByText("Results go to your Inbox.", { exact: false })).toBeVisible();

  // A second click turns it back off; a third leaves it on.
  await watch.click();
  await watch.click();
  await expect(watch).toHaveAttribute("aria-checked", "false");
  await watch.click();
  await expect(watch).toHaveAttribute("aria-checked", "true");
  await expect(dialog.getByText("only when something changed", { exact: false })).toBeVisible();
  await settled(watch);
  await shot(page, testInfo, "watch-switch-on");
  await dialog.getByRole("button", { name: "Schedule it" }).click();
  await expect(dialog).toHaveCount(0);

  const saved = async () => {
    const res = await request.get(`${backend}/api/schedules`, { headers });
    const { tasks } = (await res.json()) as { tasks: { id: string; title: string; only_when_changed?: boolean }[] };
    return tasks.find((t) => t.title === title);
  };
  await expect.poll(async () => (await saved())?.only_when_changed).toBe(true);

  // Edit shows it on, and switching it off saves.
  await page.getByText(title).click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Edit scheduled task" });
  const editWatch = edit.getByRole("switch", { name: "Only tell me when something changed" });
  await expect(editWatch).toHaveAttribute("aria-checked", "true");
  await editWatch.click();
  await edit.getByRole("button", { name: "Save changes" }).click();
  await expect(edit).toHaveCount(0);
  await expect.poll(async () => (await saved())?.only_when_changed ?? false).toBe(false);

  const task = await saved();
  if (task) await request.delete(`${backend}/api/schedules/${task.id}`, { headers });
});

test("The switch fits in a short, dark window", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1100, height: 560 });
  await openApp(page, { dark: true, waitForModel: false });
  await page.getByRole("button", { name: "Scheduled", exact: true }).first().click();
  await page.getByLabel("Describe a task").fill("Tell me when the opening hours on the town hall page change.");
  await page.getByRole("button", { name: "Set up this task" }).click();
  const dialog = page.getByRole("dialog", { name: "New scheduled task" });
  const watch = dialog.getByRole("switch", { name: "Only tell me when something changed" });
  await watch.scrollIntoViewIfNeeded();
  await expect(watch).toBeInViewport();
  await watch.click();
  await expect(watch).toHaveAttribute("aria-checked", "true");
  await settled(watch);
  await shot(page, testInfo, "watch-switch-short-dark");
});
