import { expect, type APIRequestContext, type Locator, type Page, type TestInfo } from "@playwright/test";

/**
 * Opens zWork fresh (browser dev mode: no sign-in, no onboarding) and waits for
 * the composer and, unless `waitForModel` is false, the model list.
 */
export async function openApp(page: Page, opts: { dark?: boolean; waitForModel?: boolean } = {}) {
  await page.addInitScript((dark) => {
    // Only on the first load of a test, so a reload keeps what the test changed.
    if (sessionStorage.getItem("e2e-init")) return;
    sessionStorage.setItem("e2e-init", "1");
    localStorage.clear();
    localStorage.setItem("zwork.theme", dark ? "dark" : "light");
    // These flows start in chat; the desktop app opens on Home unless the user picked chat.
    localStorage.setItem("zwork:start-view", "chat");
  }, !!opts.dark);
  await page.goto("/");
  await expect(composer(page)).toBeVisible({ timeout: 30_000 });
  // The composer shows up before the model list has loaded. Most tests use the
  // model picker, so wait until it shows the test model. Sending in that gap
  // is covered by its own test ("right after launch" in app.e2e.ts).
  if (opts.waitForModel === false) return;
  await expect(page.getByRole("button", { name: /E2E model/ }).first()).toBeVisible({ timeout: 30_000 });
}

/**
 * Opens Settings the way a person does: the account button at the foot of
 * the sidebar, then Settings in its menu.
 */
export async function openSettings(page: Page) {
  await page.getByTitle(/settings and account$/).click();
  await page.getByRole("menu", { name: "Account" }).getByRole("menuitem", { name: /^Settings/ }).click();
}

export function composer(page: Page): Locator {
  return page.locator("textarea:visible").first();
}

/** Types a message the way a person does and presses Send. */
export async function send(page: Page, text: string) {
  const box = composer(page);
  await box.click();
  await box.fill(text);
  await page.getByRole("button", { name: "Send", exact: true }).click();
}

/**
 * Waits until the reply has finished streaming (the Send button is back) and
 * the start screen has finished fading out. While it fades (about 0.3 s) its
 * own composer is still on the page (inert, so it can't be clicked), so there
 * are two Send buttons.
 */
export async function waitForTurnEnd(page: Page) {
  await expect(page.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0, { timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(1);
}

/**
 * Gives the app one earlier chat and goes back to the start page, so screens
 * look the way they do for someone with history (and the chat list isn't
 * empty or full depending on which tests ran first).
 */
export async function seedHistory(page: Page) {
  await send(page, "hello");
  await expect(page.getByText("Hello from the test model. Everything is working.").last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.getByRole("button", { name: /^New chat/ }).first().click();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(1);
  await expect(composer(page)).toBeVisible();
}

/** Saves a screenshot into the report, so a reviewer can look at the UI without running it. */
export async function shot(page: Page, testInfo: TestInfo, name: string) {
  await testInfo.attach(name, { body: await page.screenshot({ fullPage: false }), contentType: "image/png" });
}

/** Fails if any part of the element is outside the window (the "menu cut off at the top" bug). */
export async function expectInsideViewport(page: Page, el: Locator, what: string) {
  const box = await el.boundingBox();
  const vp = page.viewportSize()!;
  expect(box, `${what} should be on screen`).not.toBeNull();
  const b = box!;
  const off = [
    b.y < 0 && `top is ${Math.round(-b.y)}px above the window`,
    b.x < 0 && `left edge is ${Math.round(-b.x)}px off screen`,
    b.y + b.height > vp.height + 1 && `bottom is ${Math.round(b.y + b.height - vp.height)}px below the window`,
    b.x + b.width > vp.width + 1 && `right edge is ${Math.round(b.x + b.width - vp.width)}px off screen`,
  ].filter(Boolean);
  expect(off, `${what} is cut off`).toEqual([]);
}

/**
 * Removes the crew members with these names. The backend keeps one crew for the
 * whole run, so a crew test calls this first and a retry starts from the same crew.
 */
const crewBackend = () => `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const crewHeaders = () => ({ "x-zwork-token": process.env.E2E_TOKEN || "e2e" });

/** The crew members the e2e backend has right now. */
export async function listCrew(request: APIRequestContext): Promise<{ id: string; name: string }[]> {
  const res = await request.get(`${crewBackend()}/api/crew`, { headers: crewHeaders() });
  expect(res.ok(), "list crew").toBe(true);
  return res.json();
}

export async function removeCrew(request: APIRequestContext, names: string[]) {
  const backend = crewBackend();
  const headers = crewHeaders();
  const wanted = new Set(names.map((n) => n.toLowerCase()));
  for (const m of await listCrew(request)) {
    if (!wanted.has(m.name.toLowerCase())) continue;
    const del = await request.delete(`${backend}/api/crew/${m.id}`, { headers });
    expect(del.ok(), `remove ${m.name}`).toBe(true);
  }
}
