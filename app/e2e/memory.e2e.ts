// Memory (Settings > Memory): zWork notes what's worth keeping after a chat,
// and the person can see, change and forget each memory, or turn memory off.
// Checked in light and dark, and in a short window.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page, TestInfo } from "@playwright/test";
import { MEMORY_NOTE } from "./fake-model.mjs";
import { expect, test } from "./test";
import { openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
// Local copies for the reviewer, besides the report attachments (not committed).
const qaDir = process.env.E2E_QA_SHOTS;

async function snap(page: Page, testInfo: TestInfo, name: string) {
  await shot(page, testInfo, name);
  if (qaDir) {
    mkdirSync(qaDir, { recursive: true });
    await page.screenshot({ path: join(qaDir, `${name}.png`) });
  }
}

async function openMemory(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: /^Memory/ }).first().click();
  await expect(page.getByRole("heading", { name: "Memory", exact: true })).toBeVisible();
}

for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";
  test(`memory: notes a preference from a chat, edit, forget, turn off (${theme})`, async ({ page, request }, testInfo) => {
    await request.put(`${backend}/api/settings`, { headers, data: { memory_enabled: true } });
    await request.delete(`${backend}/api/memory`, { headers });
    const titles = async () =>
      ((await (await request.get(`${backend}/api/memory`, { headers })).json()).entries as { title: string }[]).map((e) => e.title);
    try {
      await openApp(page, { dark });

      // A finished chat leaves a note behind, with no button to press.
      await send(page, "[e2e:remember] Please always write dates day first.");
      await waitForTurnEnd(page);
      await expect.poll(titles, { timeout: 20_000 }).toContain(MEMORY_NOTE);

      // One with a long title, to check it truncates instead of pushing the buttons off.
      const long = "Prefers short replies with the answer first and the details after, never the other way round, in every chat";
      await request.post(`${backend}/api/memory`, { headers, data: { title: long, body: "Keep it brief.", kind: "preference" } });
      await request.post(`${backend}/api/memory`, { headers, data: { title: "Dana runs the Lisbon office", body: "Dana Reyes, ops lead.", kind: "person" } });

      await openMemory(page);
      // The page really is in the theme under test (a dark pass that renders light checks nothing).
      await expect(page.locator("html")).toHaveClass(new RegExp(`\\b${theme}\\b`));
      const toggle = page.getByRole("switch", { name: "Remember things between chats" });
      await expect(toggle).toHaveAttribute("aria-checked", "true");
      await expect(page.getByText(MEMORY_NOTE)).toBeVisible();
      await expect(page.getByText("From a chat").first()).toBeVisible();
      // The note's Markdown reads as plain text in the list.
      await expect(page.getByText("Use dd/mm/yyyy in documents. Asked for day-first dates")).toBeVisible();
      await expect(page.getByText("## Observations")).toHaveCount(0);
      await expect(page.getByText("3 saved")).toBeVisible();
      await snap(page, testInfo, `memory-list-${theme}`);

      // Strict for this panel. The shared danger button (Page.tsx, red text on a
      // red tint) is a known contrast gap on every screen that uses it, tracked
      // in a11y-baseline.json, so it's left out here.
      const axe = await new AxeBuilder({ page }).include("main").exclude(".border-error\\/30").analyze();
      expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join("; ")}`)).toEqual([]);

      // Edit: fix the title.
      await page.getByRole("button", { name: "Edit “Dana runs the Lisbon office”" }).click();
      const title = page.getByRole("textbox", { name: "Title" });
      await title.fill("Dana runs the Porto office");
      await snap(page, testInfo, `memory-edit-${theme}`);
      await page.getByRole("button", { name: "Save", exact: true }).click();
      await expect(page.getByText("Dana runs the Porto office")).toBeVisible();
      await expect.poll(titles).toContain("Dana runs the Porto office");

      // Forget one, through the confirm dialog. Cancel first: nothing goes.
      await page.getByRole("button", { name: `Forget “${MEMORY_NOTE}”` }).click();
      const dialog = page.getByRole("alertdialog", { name: "Forget this memory?" });
      await expect(dialog).toBeVisible();
      await snap(page, testInfo, `memory-forget-confirm-${theme}`);
      await dialog.getByRole("button", { name: "Cancel" }).click();
      await expect(page.getByText(MEMORY_NOTE)).toBeVisible();
      await page.getByRole("button", { name: `Forget “${MEMORY_NOTE}”` }).click();
      await page.getByRole("alertdialog", { name: "Forget this memory?" }).getByRole("button", { name: "Forget", exact: true }).click();
      await expect(page.getByText(MEMORY_NOTE)).toHaveCount(0);
      await expect.poll(titles).not.toContain(MEMORY_NOTE);

      // Turn it off: saved in settings, and the next chat notes nothing.
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-checked", "false");
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).memory_enabled)
        .toBe(false);
      await expect(page.getByText(/^Off\. zWork won't save anything new/)).toBeVisible();
      // The switch is still visible when off: its border is at least 3:1 against the card it sits on.
      const offContrast = await toggle.evaluate((el) => {
        const parse = (c: string) => (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
        const lum = (c: number[]) => {
          const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        let bg = el.parentElement;
        while (bg && /rgba\(0, 0, 0, 0\)|transparent/.test(getComputedStyle(bg).backgroundColor)) bg = bg.parentElement;
        const a = lum(parse(getComputedStyle(el).borderTopColor));
        const b = lum(parse(getComputedStyle(bg ?? document.body).backgroundColor));
        return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      });
      expect(offContrast).toBeGreaterThanOrEqual(3);

      // A short window: the list and the switch still fit, nothing scrolls sideways.
      await page.setViewportSize({ width: 900, height: 560 });
      await expect(toggle).toBeInViewport();
      const sideways = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
      expect(sideways).toBe(false);
      const row = page.locator("[data-memory-id]").filter({ hasText: "Prefers short replies" });
      await row.scrollIntoViewIfNeeded();
      const forget = row.getByRole("button", { name: /^Forget “Prefers short/ });
      await expect(forget).toBeInViewport();
      await snap(page, testInfo, `memory-short-window-off-${theme}`);

      // Forget everything empties the list.
      await page.getByRole("button", { name: "Forget everything", exact: true }).click();
      await page.getByRole("alertdialog", { name: "Forget everything?" }).getByRole("button", { name: "Forget everything" }).click();
      await expect(page.getByText("Nothing remembered yet")).toBeVisible();
      await expect.poll(titles).toEqual([]);
      await snap(page, testInfo, `memory-empty-${theme}`);
    } finally {
      await request.put(`${backend}/api/settings`, { headers, data: { memory_enabled: true } });
      await request.delete(`${backend}/api/memory`, { headers });
    }
  });
}

test("memory: adding one by hand, and a chat with memory off saves nothing", async ({ page, request }, testInfo) => {
  await request.delete(`${backend}/api/memory`, { headers });
  await request.put(`${backend}/api/settings`, { headers, data: { memory_enabled: false } });
  try {
    await openApp(page);
    await send(page, "[e2e:remember] Please always write dates day first.");
    await waitForTurnEnd(page);
    // Give the observer the time it would need, then check nothing came of it.
    await page.waitForTimeout(1500);
    const r = await (await request.get(`${backend}/api/memory`, { headers })).json();
    expect(r.entries).toEqual([]);

    await openMemory(page);
    await page.getByRole("button", { name: "Add memory" }).first().click();
    await page.getByRole("textbox", { name: "Title" }).fill("Invoices go to accounts@");
    await page.getByRole("textbox", { name: "Details" }).fill("Send every invoice to the accounts inbox.");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await expect(page.getByText("Invoices go to accounts@")).toBeVisible();
    await expect(page.getByText("Added by you")).toBeVisible();
    await snap(page, testInfo, "memory-added-by-hand");
  } finally {
    await request.put(`${backend}/api/settings`, { headers, data: { memory_enabled: true } });
    await request.delete(`${backend}/api/memory`, { headers });
  }
});
