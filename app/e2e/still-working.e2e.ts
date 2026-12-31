// While the AI service is quiet between a step and its answer, the reply used
// to look finished (a still "1 step" line with Copy and Regenerate under it)
// although zWork was working. And a message sent meanwhile could show as two.
import { expect, test } from "./test";
import { composer, openApp, send, shot, waitForTurnEnd } from "./helpers";

for (const dark of [false, true]) {
  test(`a quiet wait after a step still says it's working (${dark ? "dark, short" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 560 });
    await openApp(page, { dark });
    await send(page, "[e2e:step-then-quiet] Check it.");
    // The step has run and its cost is in; the answer hasn't started.
    const main = page.locator("main");
    const working = main.getByRole("button", { name: "Thinking…" });
    await expect(working).toBeVisible({ timeout: 15_000 });
    await page.waitForTimeout(2500);
    await expect(working).toBeVisible();
    await expect(main.getByRole("button", { name: "Regenerate" })).toHaveCount(0);
    await shot(page, testInfo, `quiet-wait-${dark ? "dark" : "light"}`);
    await waitForTurnEnd(page);
    await expect(main.getByRole("button", { name: /1 step/ })).toBeVisible();
    await expect(main.getByRole("button", { name: "Regenerate" })).toBeVisible();
  });
}

test("a message sent while zWork works shows once, even when the engine's update comes first", async ({ page }, testInfo) => {
  await openApp(page);
  // The answer to the click comes back after the engine's own update has.
  await page.route("**/api/chats/*/steer", async (route) => {
    const response = await route.fetch();
    await new Promise((r) => setTimeout(r, 800));
    await route.fulfill({ response });
  });
  await send(page, "[e2e:slow] Count.");
  await expect(page.getByText("part3.")).toBeVisible({ timeout: 15_000 });
  const answered = page.waitForResponse("**/api/chats/*/steer");
  await composer(page).fill("hello?");
  await composer(page).press("Enter");
  await answered;
  await page.waitForTimeout(300);
  const chips = page.getByRole("button", { name: "Cancel steer message" });
  // Counted at once: both go away by themselves when the reply ends.
  expect(await chips.count()).toBe(1);
  await shot(page, testInfo, "one-chip");
  // Asked twice on purpose, it does show twice.
  await composer(page).fill("hello?");
  await composer(page).press("Enter");
  await expect(chips).toHaveCount(2);
  await waitForTurnEnd(page);
});

test("a message zWork couldn't take while working goes back in the box", async ({ page }, testInfo) => {
  await openApp(page);
  // The first message is still on its way: the chat has no id to queue against.
  await page.route("**/api/chat/stream", async (route) => {
    await new Promise((r) => setTimeout(r, 2500));
    await route.continue();
  });
  await send(page, "[e2e:slow] Count.");
  await composer(page).fill("Also add a total.");
  await composer(page).press("Enter");
  await page.waitForTimeout(300);
  await expect(composer(page)).toHaveValue("Also add a total.");
  await shot(page, testInfo, "kept-text");
  // Once the reply has started, a failed request gives the text back too.
  await expect(page.getByText("part3.")).toBeVisible({ timeout: 15_000 });
  await page.route("**/api/chats/*/steer", (route) => route.abort());
  await composer(page).press("Enter");
  await page.waitForTimeout(300);
  await expect(composer(page)).toHaveValue("Also add a total.");
  // And when zWork can take it, it goes.
  await page.unroute("**/api/chats/*/steer");
  await composer(page).press("Enter");
  await expect(composer(page)).toHaveValue("");
  await expect(page.locator("main").getByText("Also add a total.")).toBeVisible();
  await waitForTurnEnd(page);
});
