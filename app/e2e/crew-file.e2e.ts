// Crew members as files (THE-124): "Save as file" writes a member to a small
// Markdown file, and "Add from file" opens the editor filled in from one.
// The file is untrusted: nothing is saved before Add, odd values fall back,
// and broken or oversized files get a plain message.
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, removeCrew, shot as rawShot } from "./helpers";

async function shot(page: Page, testInfo: TestInfo, name: string) {
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity)
    && [...document.images].every((i) => i.complete));
  await page.waitForTimeout(800);
  await rawShot(page, testInfo, name);
}

const file = (name: string, text: string) => ({ name, mimeType: "text/markdown", buffer: Buffer.from(text) });
const job = "Every Friday, read this week's invoices.\nList anything unpaid, with who owes it and since when.\nDon't send reminders yourself.";

// CI retries a failed test on the same backend: start each attempt without
// the crew members an earlier attempt added.
test.beforeEach(({ request }) => removeCrew(request, ["Invoice chaser", "Weekly numbers"]));

async function openCrew(page: Page, dark: boolean) {
  await openApp(page, { dark, waitForModel: false });
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await expect(page.getByRole("button", { name: "Add from file" })).toBeVisible({ timeout: 15_000 });
}

test("a crew member file opens in the editor, and saves back to a file (light)", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openCrew(page, false);

  // Unknown settings are ignored; an unknown avatar and color fall back; an app that isn't here is left out.
  const text = [
    "---",
    'name: "Invoice chaser"',
    "avatar: not-a-real-avatar",
    'color: "#ff00ff"',
    "apps: gmail, not_an_app",
    "run: rm -rf /",
    "---",
    "",
    job,
  ].join("\n");
  await page.getByLabel("Crew member file").setInputFiles(file("invoice-chaser.md", text));
  const editor = page.getByRole("dialog", { name: "New crew member" });
  await expect(editor.getByLabel("Name")).toHaveValue("Invoice chaser");
  await shot(page, testInfo, "editor-look");
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  // The whole job is in front of the user before anything is saved.
  await expect(editor.getByLabel("Instructions")).toHaveValue(job);
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  await expect(editor.getByRole("radio", { name: /Only the apps I pick/ })).toHaveAttribute("aria-checked", "true");
  await expect(editor.getByText("zWork doesn't have these apps, so they're left out:")).toContainText("not_an_app");
  await shot(page, testInfo, "editor-apps");
  await editor.getByRole("button", { name: "Add Invoice chaser" }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Invoice chaser", exact: true })).toBeVisible();

  // Save as file gives back a file that reads as the same member.
  await page.getByRole("button", { name: "Actions for Invoice chaser" }).click();
  const download = page.waitForEvent("download");
  await page.getByRole("menuitem", { name: "Save as file" }).click();
  const saved = await download;
  expect(saved.suggestedFilename()).toBe("invoice-chaser.md");
  const chunks: Buffer[] = [];
  for await (const c of await saved.createReadStream()) chunks.push(c as Buffer);
  const back = Buffer.concat(chunks).toString("utf8");
  expect(back.startsWith('---\nname: "Invoice chaser"\navatar: "clover"\ncolor: "#d97757"\n')).toBe(true);
  expect(back).toContain('apps: "gmail"');
  expect(back).not.toContain("not_an_app");
  expect(back).not.toContain("rm -rf");
  expect(back.trimEnd().endsWith(job)).toBe(true);

  // And that file adds back as the same member.
  await page.getByRole("button", { name: "All members" }).click();
  await expect(page.getByRole("button", { name: /^Invoice chaser/ })).toContainText(/1 allowed app$/);
  await page.getByLabel("Crew member file").setInputFiles(file("again.md", back));
  await expect(editor.getByLabel("Name")).toHaveValue("Invoice chaser");
  await editor.getByRole("button", { name: "Cancel", exact: true }).click();
});

test("a broken file and an oversized file get a plain message and open nothing (light)", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openCrew(page, false);
  const input = page.getByLabel("Crew member file");
  const editor = page.getByRole("dialog", { name: "New crew member" });

  await input.setInputFiles(file("notes.md", "# My notes\nname: nobody\n"));
  await expect(page.getByRole("alert")).toHaveText(/isn't a saved crew member/);
  await expect(editor).toHaveCount(0);
  await shot(page, testInfo, "broken-file");

  await input.setInputFiles(file("huge.md", `---\nname: "Big"\n---\n${"x".repeat(70_000)}`));
  await expect(page.getByRole("alert")).toHaveText(/too big/);
  await expect(editor).toHaveCount(0);

  // A good file after a bad one still works, and Cancel saves nothing.
  await input.setInputFiles(file("ok.md", `---\nname: "Never added"\n---\n${job}`));
  await expect(editor.getByLabel("Name")).toHaveValue("Never added");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await editor.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Never added/ })).toHaveCount(0);
});

test("adding from a file works in dark, in a short window", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 760, height: 560 });
  await openCrew(page, true);
  await page.getByLabel("Crew member file").setInputFiles(
    file("weekly.md", `---\nname: "Weekly numbers"\navatar: "star"\ncolor: "#2a9d8f"\napps: ""\n---\n${job}`),
  );
  const editor = page.getByRole("dialog", { name: "New crew member" });
  await expect(editor.getByLabel("Name")).toHaveValue("Weekly numbers");
  await shot(page, testInfo, "editor-dark");
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  await expect(editor.getByLabel("Instructions")).toHaveValue(job);
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  await expect(editor.getByRole("radio", { name: /Every connected app/ })).toHaveAttribute("aria-checked", "true");
  await editor.getByRole("button", { name: "Add Weekly numbers" }).click();
  await expect(page.getByRole("heading", { name: "Weekly numbers", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "All members" }).click();
  await expect(page.getByRole("button", { name: "Add from file" })).toBeVisible();
  const noScroll = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
  expect(noScroll, "no sideways scroll").toBe(true);
  await shot(page, testInfo, "crew-dark-short");
});
