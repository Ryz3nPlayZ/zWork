// A file the agent made opens inside zWork for a quick look, instead of
// leaving the app. Real UI + real backend, fake model.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

test("a Markdown file opens in a preview, and Escape closes it", async ({ page }, testInfo) => {
  await openApp(page);
  await send(page, "[e2e:file] Save a short report.");
  await expect(page.getByText(/I saved/)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByTitle("Open e2e-report.md").click();

  const dialog = page.getByRole("dialog", { name: "e2e-report.md" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("heading", { name: "E2E report" })).toBeVisible();
  await expect(dialog.getByText("All good.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Open", exact: true })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Show in folder" })).toBeVisible();
  await expectInsideViewport(page, dialog, "file preview");
  await shot(page, testInfo, "preview-markdown");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  // A second click opens it again.
  await page.getByTitle("Open e2e-report.md").click();
  await expect(page.getByRole("dialog", { name: "e2e-report.md" })).toBeVisible();
});

test("a CSV file shows as a table, on screen in a short dark window", async ({ page }, testInfo) => {
  await openApp(page, { dark: true });
  await page.setViewportSize({ width: 1000, height: 560 });
  await send(page, "[e2e:csv] Save the sales numbers.");
  await expect(page.getByText(/with the numbers/)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByTitle("Open e2e-sales.csv").click();

  const dialog = page.getByRole("dialog", { name: "e2e-sales.csv" });
  await expect(dialog).toBeVisible();
  const table = dialog.getByRole("table");
  await expect(table.getByRole("columnheader", { name: "Customer" })).toBeVisible();
  // The comma inside quotes stays in one cell.
  await expect(table.getByRole("cell", { name: "Acme, Inc." })).toBeVisible();
  await expect(table.getByRole("row")).toHaveCount(3);
  await expectInsideViewport(page, dialog, "file preview");
  await shot(page, testInfo, "preview-table-dark-short");
});
