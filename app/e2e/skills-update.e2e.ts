// THE-155: a skill added from the store says when skills.sh has a newer
// version, and "Update" fetches it. The hash comparison runs in the backend
// (Rust tests); here detail and install are stand-ins so no internet is needed.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

async function fakeStore(page: Page) {
  let update = true;
  let installs = 0;
  await page.route("**/api/skills/store/detail**", async (route) => {
    const id = new URL(route.request().url()).searchParams.get("id")!;
    const name = id.split("/").pop()!;
    await route.fulfill({
      json: { id, name, description: `${name} playbook`, license: null, source: "anthropics/knowledge-work-plugins", url: "", instructions: "# Steps", truncated: false, files: ["SKILL.md"], scripts: 0, flags: [], scan_partial: false, installed: { source: "user", from_store: true, update } },
    });
  });
  await page.route("**/api/skills/store/install", async (route) => {
    installs++;
    await new Promise((r) => setTimeout(r, 800)); // time to see "Updating"
    update = false;
    await route.fulfill({ json: { ok: true } });
  });
  return { installs: () => installs };
}

async function openInvoiceChase(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: "Skills", exact: true }).first().click();
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  await pack.getByRole("button", { name: "Invoice chase" }).click();
  await expect(page.getByRole("heading", { name: "Invoice chase", level: 1 })).toBeVisible();
}

const sizes = [
  { name: "light", dark: false, width: 760, height: 600 },
  { name: "dark", dark: true, width: 760, height: 600 },
  { name: "short window", dark: false, width: 560, height: 420 },
];

for (const size of sizes) {
  test(`a store skill with a newer version can be updated (${size.name})`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width: size.width, height: size.height });
    const store = await fakeStore(page);
    await openApp(page, { dark: size.dark });
    await openInvoiceChase(page);

    await expect(page.getByText("Update available")).toBeVisible();
    const update = page.getByRole("button", { name: "Update", exact: true });
    await update.scrollIntoViewIfNeeded(); // the page can open scrolled, as it did before this change
    await expectInsideViewport(page, update, "Update");
    await expect(page.getByRole("button", { name: "Remove" })).toBeVisible();
    await shot(page, testInfo, `update available ${size.name}`);

    await update.click();
    const updating = page.getByRole("button", { name: "Updating" });
    await expect(updating).toBeDisabled(); // a second click can't start a second install
    await expect(page.getByRole("button", { name: "Remove" })).toBeDisabled();

    await expect(page.getByText("Added", { exact: true })).toBeVisible();
    await expect(page.getByText("Update available")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^Updat/ })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Remove" })).toBeEnabled();
    expect(store.installs()).toBe(1);
    await shot(page, testInfo, `updated ${size.name}`);
  });
}
