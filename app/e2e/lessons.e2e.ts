// Learning from chats that went well (THE-141): off until the user turns it
// on in Settings > Privacy. Then a task that worked, followed by a message
// that doesn't complain, leaves one note, and the user can delete it.
import AxeBuilder from "@axe-core/playwright";
import { REPLIES } from "./fake-model.mjs";
import { expect, test } from "./test";
import { openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

for (const dark of [false, true]) {
  test(`learns from a chat that went well, and forgets on request (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await request.put(`${backend}/api/settings`, { headers, data: { learn_from_runs: false } });
    await request.delete(`${backend}/api/lessons`, { headers });
    const count = async () => (await (await request.get(`${backend}/api/lessons`, { headers })).json()).count;
    try {
      await openApp(page, { dark });
      await openSettings(page);
      await page.getByRole("button", { name: /^Privacy/ }).click();

      // Off by default, and nothing to delete yet.
      const toggle = page.getByRole("switch", { name: "Learn from chats that went well" });
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect(page.getByText("What zWork learned")).toHaveCount(0);

      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "true");
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).learn_from_runs)
        .toBe(true);
      await expect(page.getByText("Nothing yet.")).toBeVisible();
      await expect(page.getByRole("button", { name: "Delete", exact: true })).toBeDisabled();

      // A task that worked, then a reply that doesn't complain: one note.
      await page.getByRole("button", { name: "Back to chat" }).click();
      await send(page, "[e2e:tool] Check the command works.");
      await expect(page.getByText(REPLIES.toolDone)).toBeVisible({ timeout: 30_000 });
      await waitForTurnEnd(page);
      await send(page, "Thanks, that's great.");
      await waitForTurnEnd(page);
      await expect.poll(count).toBe(1);

      await openSettings(page);
      await page.getByRole("button", { name: /^Privacy/ }).click();
      await expect(page.getByText("1 note. You can read it, change it or delete it.")).toBeVisible();
      await expect(page.getByRole("button", { name: "Show the file" })).toBeEnabled();
      await page.getByText("What zWork learned").scrollIntoViewIfNeeded();
      await shot(page, testInfo, `privacy-learn-on-${dark ? "dark" : "light"}`);

      const axe = await new AxeBuilder({ page })
        .include('[role="switch"][aria-label="Learn from chats that went well"]')
        .analyze();
      expect(axe.violations).toEqual([]);

      // Delete asks first; Cancel keeps the note.
      await page.getByRole("button", { name: "Delete", exact: true }).click();
      const dialog = page.getByRole("alertdialog", { name: "Delete what zWork learned?" });
      await expect(dialog).toBeVisible();
      await shot(page, testInfo, `privacy-learn-delete-${dark ? "dark" : "light"}`);
      await dialog.getByRole("button", { name: "Cancel" }).click();
      expect(await count()).toBe(1);

      await page.getByRole("button", { name: "Delete", exact: true }).click();
      await page.getByRole("alertdialog", { name: "Delete what zWork learned?" }).getByRole("button", { name: "Delete" }).click();
      await expect(page.getByText("Nothing yet.")).toBeVisible();
      expect(await count()).toBe(0);

      // Turning it off hides the empty row again.
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect(page.getByText("What zWork learned")).toHaveCount(0);
    } finally {
      await request.put(`${backend}/api/settings`, { headers, data: { learn_from_runs: false } });
      await request.delete(`${backend}/api/lessons`, { headers });
    }
  });
}
