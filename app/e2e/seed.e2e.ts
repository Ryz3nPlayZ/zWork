// Seed for the Playwright planner and generator agents (.claude/agents): the
// state every generated test starts from. Also a smoke check that the app opens.
import { expect, test } from "./test";
import { composer, openApp } from "./helpers";

test("seed: the app opens and the composer is ready", async ({ page }) => {
  await openApp(page);
  await expect(composer(page)).toBeVisible();
});
