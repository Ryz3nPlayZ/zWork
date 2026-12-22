// The menu under the message box says what zWork will really do, also when the
// check before risky actions is switched in Settings instead of in that menu.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const picker = (page: Page, label: string) => page.getByRole("button", { name: `Security preset: ${label}` });

/** Turns the Settings switch over and goes back to the chat. */
async function flipSwitch(page: Page, to: boolean) {
  await openSettings(page);
  await page.getByRole("button", { name: /^Computer access/ }).click();
  const toggle = page.getByRole("switch", { name: "Skip the check before risky actions" });
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", String(to));
  await page.getByRole("button", { name: "Back to chat" }).click();
  await expect(toggle).toBeHidden();
}

async function pick(page: Page, from: string, to: string) {
  await picker(page, from).click();
  await page.getByRole("menuitemradio", { name: new RegExp(`^${to}`) }).click();
  await expect(picker(page, to)).toBeVisible();
}

for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";
  test(`the message box says when the check is off (${theme})`, async ({ page }, testInfo) => {
    await openApp(page, { dark });
    await expect(picker(page, "Ask before changes")).toBeVisible();

    await flipSwitch(page, true);
    await expect(picker(page, "Edit automatically")).toBeVisible();
    await expect(picker(page, "Ask before changes")).toHaveCount(0);
    await picker(page, "Edit automatically").click();
    await expect(page.getByRole("menuitemradio", { checked: true })).toHaveText(/^Edit automatically/);
    // The menu blurs in; take the picture once it has settled.
    await page.getByRole("menu").evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
    await shot(page, testInfo, `safety-label-${theme}`);
    await page.getByRole("menuitemradio", { name: /^Edit automatically/ }).click();

    // The label and the message sent say the same.
    const sent = page.waitForRequest((r) => r.url().endsWith("/api/chat/stream") && r.method() === "POST");
    await send(page, "hello");
    expect((await sent).postDataJSON().auto_approve_destructive).toBe(true);
    await waitForTurnEnd(page);

    // Switched off in Settings, or picked here: both ways it asks again.
    await flipSwitch(page, false);
    await expect(picker(page, "Ask before changes")).toBeVisible();
    await flipSwitch(page, true);
    await pick(page, "Edit automatically", "Ask before changes");
    const asks = page.waitForRequest((r) => r.url().endsWith("/api/chat/stream") && r.method() === "POST");
    await send(page, "hello again");
    expect((await asks).postDataJSON().auto_approve_destructive).toBe(false);
    await waitForTurnEnd(page);

    // Plan first changes nothing whatever the switch says; full access keeps its name.
    await pick(page, "Ask before changes", "Plan first");
    await flipSwitch(page, true);
    await expect(picker(page, "Plan first")).toBeVisible();
    await pick(page, "Plan first", "Full access");
    await flipSwitch(page, false);
    await expect(picker(page, "Ask before changes")).toBeVisible();
  });
}

test("the choice in Settings survives a restart, both ways", async ({ page }) => {
  const sends = async (text: string) => {
    const sent = page.waitForRequest((r) => r.url().endsWith("/api/chat/stream") && r.method() === "POST");
    await send(page, text);
    const skips = (await sent).postDataJSON().auto_approve_destructive;
    await waitForTurnEnd(page);
    return skips;
  };
  const restart = async (label: string) => {
    await page.reload();
    await expect(picker(page, label)).toBeVisible({ timeout: 30_000 });
    await expect(page.getByRole("button", { name: /E2E model/ }).first()).toBeVisible({ timeout: 30_000 });
  };
  await openApp(page);

  // Off in Settings after a looser pick in the menu: it asks, also after a restart.
  for (const looser of ["Edit automatically", "Full access"]) {
    await pick(page, "Ask before changes", looser);
    await flipSwitch(page, false);
    await restart("Ask before changes");
    expect(await sends("hello")).toBe(false);
  }

  await flipSwitch(page, true);
  await restart("Edit automatically");
  expect(await sends("hello again")).toBe(true);

  // Plan first comes back as it was picked, and asking.
  await pick(page, "Edit automatically", "Plan first");
  await flipSwitch(page, true);
  await restart("Plan first");
  expect(await sends("hello once more")).toBe(false);
});
