// Error reports (THE-166): on by default, one plain switch in Settings >
// Privacy turns them off, and the choice is saved by the backend.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { openApp, openSettings, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

for (const dark of [false, true]) {
  test(`error reports can be turned off in Settings (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    await request.put(`${backend}/api/settings`, { headers, data: { error_reports_enabled: true } });
    try {
      await openApp(page, { dark, waitForModel: false });
      await openSettings(page);
      await page.getByRole("button", { name: /^Privacy/ }).click();

      const toggle = page.getByRole("switch", { name: "Send error reports" });
      await expect(toggle).toHaveAttribute("aria-checked", "true");
      await expect(page.getByText(/Never your messages, file names, or keys/)).toBeVisible();
      // Same facts as the privacy policy (legal/PRIVACY.md): zWork's own models go through our server.
      await expect(page.getByText(/we keep a copy of that text until you ask us to delete it/)).toBeVisible();
      await expect(page.getByText(/linked to your account when you're signed in/i)).toBeVisible();

      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).error_reports_enabled)
        .toBe(false);
      await shot(page, testInfo, `privacy-error-reports-off-${dark ? "dark" : "light"}`);

      const axe = await new AxeBuilder({ page }).include('[role="switch"][aria-label="Send error reports"]').analyze();
      expect(axe.violations).toEqual([]);

      // A second click turns it back on, and the choice survives a restart.
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "true");
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).error_reports_enabled)
        .toBe(false);
      await page.reload();
      await openSettings(page);
      await page.getByRole("button", { name: /^Privacy/ }).click();
      await expect(page.getByRole("switch", { name: "Send error reports" })).toHaveAttribute("aria-checked", "false");
    } finally {
      await request.put(`${backend}/api/settings`, { headers, data: { error_reports_enabled: true } });
    }
  });
}
