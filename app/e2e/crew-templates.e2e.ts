// Ready-made crew (THE-124): the Crew page offers members with a job already
// written. Picking one opens the editor filled in; adding it puts the member
// in the crew and takes the template out of the gallery.
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { listCrew, openApp, removeCrew, shot as rawShot } from "./helpers";
import { CREW_TEMPLATES } from "../src/components/crew/crewTemplates";

// Screenshots wait for fades and avatar images, so the reviewer sees the final frame.
async function shot(page: Page, testInfo: TestInfo, name: string) {
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity)
    && [...document.images].every((i) => i.complete));
  // The fabric avatar draws its texture after mount; give it a moment.
  await page.waitForTimeout(800);
  await rawShot(page, testInfo, name);
}

// The backend keeps one crew for the whole run, so each case adds a different member.
const cases = [
  { name: "Chief of Staff", dark: false, size: { width: 1280, height: 800 } },
  { name: "Bookkeeper", dark: true, size: { width: 760, height: 560 } },
  { name: "Website Coach", dark: false, size: { width: 560, height: 420 } },
];

// The backend keeps one crew for the whole run, and CI retries a failed test
// against it, so each test first removes the members this file adds.
test.beforeEach(({ request }) => removeCrew(request, [...cases.map((c) => c.name), "Hiring helper"]));

for (const c of cases) {
  test(`a ready-made member can be added (${c.name}, ${c.dark ? "dark" : "light"}, ${c.size.width}x${c.size.height})`, async ({ page, request }, testInfo) => {
    await page.setViewportSize(c.size);
    await openApp(page, { dark: c.dark, waitForModel: false });
    await page.getByRole("button", { name: "Crew", exact: true }).click();

    const gallery = page.getByRole("region", { name: "Ready-made members" });
    const card = gallery.getByRole("button", { name: new RegExp(`^${c.name}`) });
    await expect(card).toBeVisible({ timeout: 15_000 });
    // Every ready-made member not yet in the crew is on offer.
    const taken = new Set((await listCrew(request)).map((m) => m.name.trim().toLowerCase()));
    for (const t of CREW_TEMPLATES.filter((t) => !taken.has(t.name.toLowerCase())))
      await expect(gallery.getByRole("button", { name: new RegExp(`^${t.name}`) })).toHaveCount(1);
    await card.scrollIntoViewIfNeeded();
    await shot(page, testInfo, "gallery");

    await card.click();
    const editor = page.getByRole("dialog", { name: "New crew member" });
    await expect(editor.getByLabel("Name")).toHaveValue(c.name);
    await shot(page, testInfo, "editor-look");
    await editor.getByRole("button", { name: "Next", exact: true }).click();
    await expect(editor.getByLabel("Instructions")).toHaveValue(CREW_TEMPLATES.find((t) => t.name === c.name)!.instructions);
    await shot(page, testInfo, "editor-instructions");
    await editor.getByRole("button", { name: "Next", exact: true }).click();
    await editor.getByRole("button", { name: `Add ${c.name}` }).click();
    await expect(editor).toHaveCount(0);

    // Back on the page: the member is in the crew, the template is gone.
    // Saving opens the new member's own page.
    await expect(page.getByRole("heading", { name: c.name, exact: true })).toBeVisible();
    await page.getByRole("button", { name: "All members" }).click();
    await expect(page.getByRole("heading", { name: "Crew", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: new RegExp(`^${c.name}`) })).toHaveCount(1);
    await expect(gallery.getByRole("button", { name: new RegExp(`^${c.name}`) })).toHaveCount(0);
    const noScroll = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
    expect(noScroll, "no sideways scroll").toBe(true);
    await shot(page, testInfo, "after-add");
  });
}

test("cancelling a ready-made member adds nothing, and a renamed one keeps its template", async ({ page }, testInfo) => {
  await openApp(page, { waitForModel: false });
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  const gallery = page.getByRole("region", { name: "Ready-made members" });
  const inGallery = (name: string) => gallery.getByRole("button", { name: new RegExp(`^${name}`) });
  const anywhere = (name: string) => page.getByRole("button", { name: new RegExp(`^${name}`) });
  await expect(inGallery("Researcher")).toBeVisible({ timeout: 15_000 });
  // Member cards are the page's cards outside the ready-made gallery.
  const memberCount = () => page.evaluate(() =>
    [...document.querySelectorAll("main button")].filter((b) =>
      b.className.includes("min-h-[136px]") && !b.closest('section[aria-label="Ready-made members"]')).length);
  const membersBefore = await memberCount();

  // Cancel: nothing is added and the template stays.
  await inGallery("Researcher").click();
  const editor = page.getByRole("dialog", { name: "New crew member" });
  await expect(editor.getByLabel("Name")).toHaveValue("Researcher");
  await editor.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await expect(inGallery("Researcher")).toHaveCount(1);
  await expect(anywhere("Researcher")).toHaveCount(1);
  expect(await memberCount()).toBe(membersBefore);

  // Renamed before Add: the member gets the new name and the template stays.
  await inGallery("Recruiter").click();
  await editor.getByLabel("Name").fill("Hiring helper");
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  await editor.getByRole("button", { name: "Next", exact: true }).click();
  await editor.getByRole("button", { name: "Add Hiring helper" }).click();
  await expect(page.getByRole("heading", { name: "Hiring helper", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "All members" }).click();
  await expect(anywhere("Hiring helper")).toHaveCount(1);
  await expect(inGallery("Recruiter")).toHaveCount(1);
  expect(await memberCount()).toBe(membersBefore + 1);
  await shot(page, testInfo, "renamed-member");
});
