// THE-155 item 5: a store skill's page says what a quick scan of its programs
// found (going online, reading saved passwords, changing AI app settings,
// starting on their own), and that the scan is not a guarantee. The scan
// itself runs in the backend (Rust tests); here the detail call is a stand-in
// so the test needs no internet.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

async function fakeDetail(page: Page, scan: { scripts: number; flags: string[]; scan_partial: boolean }) {
  await page.route("**/api/skills/store/detail**", async (route) => {
    const id = new URL(route.request().url()).searchParams.get("id")!;
    const name = id.split("/").pop()!;
    await route.fulfill({
      json: { id, name, description: `${name} playbook`, license: null, source: "anthropics/knowledge-work-plugins", url: "", instructions: "# Steps", truncated: false, files: ["SKILL.md", "scripts/send.py"], installed: null, ...scan },
    });
  });
}

async function openInvoiceChase(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: "Skills", exact: true }).first().click();
  // The pack sits under the Small business kind of skills.
  await page.getByRole("button", { name: "Small business", exact: true }).click();
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  await pack.getByRole("button", { name: "Invoice chase" }).click();
  await expect(page.getByRole("heading", { name: "Invoice chase", level: 1 })).toBeVisible();
  return page.getByTestId("skill-scan");
}

for (const dark of [false, true]) {
  test(`a skill's page lists what the quick scan found (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: 760, height: 640 });
    await fakeDetail(page, { scripts: 2, flags: ["online", "secrets", "ai_settings", "startup"], scan_partial: true });
    await openApp(page, { dark });
    const scan = await openInvoiceChase(page);

    await expect(scan).toContainText("This skill comes with 2 small programs zWork may run on your computer. A quick look at them found they:");
    await expect(scan.getByRole("listitem")).toHaveText([
      "can go online",
      "can read saved passwords and keys",
      "can change the settings of zWork or other AI apps",
      "can set themselves to start on their own",
    ]);
    await expect(scan).toContainText("This is a quick check, not a guarantee, and it only looked at part of them. Only add it if you trust who shared it.");
    await expect(scan).not.toContainText(/malicious|safe/i);
    await scan.scrollIntoViewIfNeeded();
    await shot(page, testInfo, `scan flags ${dark ? "dark" : "light"}`);

    const axe = await new AxeBuilder({ page })
      .include("[data-testid=skill-scan]")
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
  });
}

test("with one program the list reads in the singular", async ({ page }) => {
  await fakeDetail(page, { scripts: 1, flags: ["online", "startup"], scan_partial: false });
  await openApp(page);
  const scan = await openInvoiceChase(page);
  await expect(scan).toContainText("1 small program zWork may run on your computer. A quick look at it found it:");
  await expect(scan.getByRole("listitem")).toHaveText(["can go online", "can set itself to start on its own"]);
});

test("in a short window a skill the scan found nothing in still says it's not a guarantee", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 560, height: 420 });
  await fakeDetail(page, { scripts: 1, flags: [], scan_partial: false });
  await openApp(page);
  const scan = await openInvoiceChase(page);
  await expect(scan).toContainText("1 small program zWork may run on your computer. A quick look at it found nothing that stood out.");
  await expect(scan).toContainText("This is a quick check, not a guarantee. Only add it if you trust who shared it.");
  await expect(scan.getByRole("listitem")).toHaveCount(0);
  await scan.scrollIntoViewIfNeeded();
  await expectInsideViewport(page, scan, "scan note");
  await shot(page, testInfo, "scan clean short window");
});
