// "Market watch" (THE-261), a suggested weekly job with parts to fill in: it
// can't be saved with "[your company]" still in it, which would search for that.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 720, height: 560 } },
]) {
  test(`Market watch asks for the names before it can be saved (${dark ? "dark" : "light"}, ${size.width}x${size.height})`, async ({ page, request }, testInfo) => {
    await page.setViewportSize(size);
    await openApp(page, { dark, waitForModel: false });
    await page.getByRole("button", { name: "Scheduled", exact: true }).first().click();
    await page.getByText("Market watch", { exact: true }).click();

    const dialog = page.getByRole("dialog", { name: "New scheduled task" });
    const save = dialog.getByRole("button", { name: "Schedule it" });
    await expect(save).toBeDisabled();
    await expect(dialog.getByText("Fill in [your company or product] and [two or three competitors] first.")).toBeVisible();
    await expectInsideViewport(page, save, "Schedule it");
    await page.waitForTimeout(400); // let it finish fading in for the screenshot
    await shot(page, testInfo, `market-watch-${dark ? "dark" : "light"}`);

    // The first part is selected, so typing replaces it. Selected text stays readable.
    const prompt = dialog.getByLabel("What zWork should do");
    const { ink, selected } = await prompt.evaluate((el) => ({ ink: getComputedStyle(el).color, selected: getComputedStyle(el, "::selection").color }));
    expect(selected).toBe(ink);
    await prompt.pressSequentially("Brightside Cleaning");
    await expect(prompt).toHaveValue(/about us, Brightside Cleaning, and about \[two or three competitors\]/);
    await expect(dialog.getByText("Fill in [two or three competitors] first.")).toBeVisible();
    await expect(save).toBeDisabled();
    await prompt.fill((await prompt.inputValue()).replace("[two or three competitors]", "Sparkle [Utrecht] and CleanCo"));
    // Brackets of the person's own are fine.
    await expect(save).toBeEnabled();
    await save.click();
    await expect(dialog).toHaveCount(0);

    const { tasks } = await (await request.get(`${backend}/api/schedules`, { headers })).json();
    const task = tasks.find((t: { title: string }) => t.title === "Market watch");
    expect(task).toMatchObject({ daily_time: "09:00", daily_weekdays: [1] });
    expect(task.prompt).toContain("Brightside Cleaning");
    // Once it exists it isn't suggested any more.
    await expect(page.getByText("What people said online about you and your competitors")).toHaveCount(0);
    await request.delete(`${backend}/api/schedules/${task.id}`, { headers });
  });
}
