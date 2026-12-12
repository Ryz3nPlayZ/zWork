// A file the agent made opens inside zWork for a quick look, instead of
// leaving the app. Real UI + real backend, fake model.
import { expect, test } from "./test";
import type { Page } from "@playwright/test";
import { expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

/** Waits for the dialog's open animation, so the screenshot shows it at rest. */
const settled = (page: Page) => page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished)));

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

test("a web page runs in a sandbox that can't reach the app", async ({ page }, testInfo) => {
  await openApp(page);
  await send(page, "[e2e:html] Make a page with the weekly numbers.");
  await expect(page.getByText(/for you to look at/)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  const chip = page.getByTitle("Open e2e-page.html");
  await chip.click();

  const dialog = page.getByRole("dialog", { name: "e2e-page.html" });
  await expect(dialog).toBeVisible();
  const frame = dialog.frameLocator('iframe[title="e2e-page.html"]');
  // The page's own script ran: it wrote the heading.
  await expect(frame.getByRole("heading", { name: "Weekly numbers, drawn by a script" })).toBeVisible();
  // ...and it couldn't reach the app's page, its storage or the network.
  await expect(frame.getByText("app:blocked storage:blocked network:blocked")).toBeVisible();
  await expect(dialog.locator("iframe")).toHaveAttribute("sandbox", "allow-scripts");
  await expect(dialog.getByRole("button", { name: "Open", exact: true })).toBeVisible();
  await expectInsideViewport(page, dialog, "web page preview");
  await settled(page);
  await shot(page, testInfo, "preview-html");

  // The page URL works without the app's token, but only as a sandboxed page.
  const src = await dialog.locator("iframe").getAttribute("src");
  expect(src).toMatch(/\/api\/files\/page\/[0-9a-f]{32}\/$/);
  expect(src).not.toMatch(/token/i);
  const res = await page.request.get(src!);
  expect(res.status()).toBe(200);
  expect(res.headers()["content-security-policy"]).toContain("sandbox allow-scripts");
  expect(res.headers()["content-security-policy"]).toContain("connect-src 'none'");
  // A made-up id gets nothing.
  expect((await page.request.get(src!.replace(/[0-9a-f]{32}\/$/, `${"0".repeat(32)}/`))).status()).toBe(404);

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("a web page keeps its own white page in the dark theme, on screen in a short window", async ({ page }, testInfo) => {
  await openApp(page, { dark: true });
  await page.setViewportSize({ width: 1000, height: 560 });
  await send(page, "[e2e:html] Make a page with the weekly numbers.");
  await expect(page.getByText(/for you to look at/)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByTitle("Open e2e-page.html").click();
  const dialog = page.getByRole("dialog", { name: "e2e-page.html" });
  const frame = dialog.frameLocator('iframe[title="e2e-page.html"]');
  await expect(frame.getByRole("heading", { name: "Weekly numbers, drawn by a script" })).toBeVisible();
  await expectInsideViewport(page, dialog, "web page preview");
  await settled(page);
  await shot(page, testInfo, "preview-html-dark-short");
});

test("a web page loads the style sheet saved next to it, and nothing above its folder", async ({ page }, testInfo) => {
  await openApp(page, { dark: true });
  await send(page, "[e2e:styled-page] Make a styled page.");
  await expect(page.getByText(/with its own style sheet/)).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByTitle("Open e2e-styled.html").click();

  const dialog = page.getByRole("dialog", { name: "e2e-styled.html" });
  const frame = dialog.frameLocator('iframe[title="e2e-styled.html"]');
  const heading = frame.getByRole("heading", { name: "Styled by a sibling file" });
  await expect(heading).toBeVisible();
  // e2e-style.css, saved beside the page, colored the heading and the box.
  await expect(heading).toHaveCSS("color", "rgb(0, 128, 0)");
  await expect(frame.locator("#box")).toHaveCSS("border-top-style", "dashed");
  await settled(page);
  await shot(page, testInfo, "preview-html-sibling-css-dark");

  // The style sheet comes with the page's CSP; a path out of the folder gets nothing.
  const src = (await dialog.locator("iframe").getAttribute("src"))!;
  const css = await page.request.get(`${src}e2e-style.css`);
  expect(css.status()).toBe(200);
  expect(css.headers()["content-type"]).toContain("text/css");
  expect(css.headers()["content-security-policy"]).toContain("sandbox allow-scripts");
  for (const evil of ["..%2f..%2fsettings.json", "%2e%2e/%2e%2e/settings.json", ".env"]) {
    expect((await page.request.get(`${src}${evil}`)).status(), evil).toBe(404);
  }
});
