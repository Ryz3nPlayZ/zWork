// Keyboard use of the shared dialog: focus stays inside while it is open and
// goes back to the button that opened it. Every dialog built on Dialog
// (new project, scheduled tasks, connectors, file preview) shares this.
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

test("Tab stays inside a dialog, and Escape returns focus to its button", async ({ page }, testInfo) => {
  await openApp(page, { waitForModel: false });
  await page.getByRole("button", { name: /Start a project|All projects/ }).first().click();
  const opener = page.getByRole("button", { name: "New project" }).first();
  await opener.focus();
  await page.keyboard.press("Enter");

  const dialog = page.getByRole("dialog", { name: "New project" });
  await expect(dialog).toBeVisible();
  // The name field asked for focus first; the dialog leaves it there.
  await expect(page.getByLabel("Name")).toBeFocused();

  const inside = () => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'));
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Tab");
    expect(await inside(), `focus left the dialog after ${i + 1} Tab presses`).toBe(true);
  }
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Shift+Tab");
    expect(await inside(), `focus left the dialog after ${i + 1} Shift+Tab presses`).toBe(true);
  }
  await shot(page, testInfo, "dialog-focus-inside");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();

  // Closing with the mouse returns focus too.
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();
});
