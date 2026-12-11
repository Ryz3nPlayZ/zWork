// Teach by doing (THE-133): after a task, "Save as a skill" asks zWork to
// write down the steps it took, and the skill shows up in Skills, where the
// person can remove it again.
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

for (const dark of [false, true]) {
  test(`a finished task can be saved as a skill and removed again${dark ? " (dark)" : ""}`, async ({ page }, testInfo) => {
    await openApp(page, { dark });

    // A plain answer did no work, so there is nothing to save.
    await send(page, "Hi there");
    await expect(page.getByText(REPLIES.hello)).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await expect(page.getByRole("button", { name: "Save as a skill" })).toHaveCount(0);

    // A task that used a tool can be saved, from its reply only.
    await send(page, "[e2e:tool] Check the command works.");
    await expect(page.getByText(REPLIES.toolDone)).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    const save = page.getByRole("button", { name: "Save as a skill" });
    await expect(save).toHaveCount(1);
    await save.hover();
    await shot(page, testInfo, "save-button");

    await save.click();
    await expect(page.getByText(REPLIES.skillSaved)).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await page.getByRole("button", { name: /1 step/ }).last().click();
    await expect(page.getByText(/Saved as a skill/)).toBeVisible();
    // Saving was the last task, so there's nothing new to save.
    await expect(page.getByRole("button", { name: "Save as a skill" })).toHaveCount(0);
    await shot(page, testInfo, "saved-reply");

    // It's in Skills, under the person's own, and can be removed.
    await openSettings(page);
    await page.getByRole("button", { name: "Skills", exact: true }).click();
    const row = page.getByText("Write the weekly report: run the check, then save a short summary.");
    await expect(row).toBeVisible({ timeout: 15_000 });
    await shot(page, testInfo, "skills-list");

    await page.getByRole("button", { name: "Remove", exact: true }).click();
    const dialog = page.getByRole("alertdialog");
    await expect(dialog.getByText(/save it again from a chat/)).toBeVisible();
    await shot(page, testInfo, "remove-confirm");
    await dialog.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(row).toHaveCount(0);
  });
}
