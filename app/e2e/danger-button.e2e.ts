// The red "danger" button (Delete, Forget, Remove) stays readable: its label
// meets 4.5:1 in light and dark, at rest and on hover. It's checked here on
// the delete-note confirm, which uses the shared Button variant "danger".
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
// Local copies for the reviewer, besides the report attachments (not committed).
const qaDir = process.env.E2E_QA_SHOTS;

for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";
  test(`the danger button's label is readable (${theme})`, async ({ page, request }, testInfo) => {
    const title = `Danger check ${theme} ${Date.now()}`;
    const made = await request.post(`${backend}/api/notes`, { headers, data: { title, body: "keep me" } });
    expect(made.ok()).toBe(true);
    await openApp(page, { dark, waitForModel: false });
    await expect(page.locator("html")).toHaveClass(new RegExp(`\\b${theme}\\b`));
    await page.getByRole("button", { name: "Notes", exact: true }).first().click();
    await expect(page.getByText(title)).toBeVisible({ timeout: 15_000 });

    await page.getByRole("button", { name: "Delete note" }).first().click();
    const confirm = page.getByRole("alertdialog", { name: `Delete "${title}"?` });
    await expect(confirm).toBeVisible();
    const del = confirm.getByRole("button", { name: "Delete" });

    const contrastIssues = async () =>
      (await new AxeBuilder({ page }).include('[role="alertdialog"]').withRules(["color-contrast"]).analyze()).violations.flatMap(
        (v) => v.nodes.map((n) => `${n.target.join(" ")}: ${n.any[0]?.message ?? v.help}`),
      );
    expect(await contrastIssues()).toEqual([]);
    await del.hover();
    expect(await contrastIssues()).toEqual([]);

    await shot(page, testInfo, `danger-button-${theme}`);
    if (qaDir) {
      mkdirSync(qaDir, { recursive: true });
      await page.screenshot({ path: join(qaDir, `danger-button-${theme}.png`) });
    }
    await confirm.getByRole("button", { name: "Cancel" }).click();
    await expect(confirm).toHaveCount(0);
  });
}
