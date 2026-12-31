// Deleting your account from Settings. The server's half (the plan ends, nothing
// about the person is left) is tried in cloud-src/api/payment-check.py; here a
// stand-in server answers, and the app must ask first, say when it didn't work,
// and end on the sign-in screen.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

const WEB = "https://app.tryzwork.app";

/** Our server, for someone on `tier`. `works` decides whether deleting succeeds. */
async function fakeServer(page: Page, tier: string) {
  const server = { works: false, asked: [] as unknown[], signedIn: true };
  await page.route("https://api.tryzwork.app/**", (r) => {
    const cors = {
      "access-control-allow-origin": r.request().headers().origin ?? WEB,
      "access-control-allow-credentials": "true",
      "access-control-allow-headers": "content-type,authorization,x-zwork-app-version,x-zwork-os",
    };
    const { pathname } = new URL(r.request().url());
    if (r.request().method() === "OPTIONS") return r.fulfill({ status: 204, headers: cors });
    if (pathname === "/api/session") {
      if (!server.signedIn) return r.fulfill({ status: 401, body: "", headers: cors });
      return r.fulfill({ json: { user_id: "ann", email: "ann@example.invalid", name: "Ann", tier }, headers: cors });
    }
    if (pathname === "/api/account/delete") {
      server.asked.push(r.request().postDataJSON());
      if (!server.works) return r.fulfill({ status: 502, body: "plan_not_ended", headers: cors });
      server.signedIn = false;
      return r.fulfill({ status: 204, headers: cors });
    }
    return r.fulfill({ json: {}, headers: cors });
  });
  return server;
}

const readable = async (page: Page, where: string) => {
  const { violations } = await new AxeBuilder({ page }).include(where).withTags(["wcag2a", "wcag2aa"]).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" | ")}`)).toEqual([]);
};

for (const dark of [false, true]) {
  test(`deleting an account asks first, and says when it didn't work (${dark ? "dark, small window" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    const server = await fakeServer(page, "pro");
    await openApp(page, { dark, waitForModel: false });
    await page.evaluate(() => window.dispatchEvent(new Event("zwork:cloud-auth-changed")));
    await expect(page.getByTitle(/^Ann.*settings and account$/)).toBeVisible();
    await openSettings(page);
    await page.getByRole("button", { name: "Account", exact: true }).click();
    const button = page.getByRole("button", { name: "Delete account" });
    await button.click();

    const dialog = page.getByRole("alertdialog", { name: "Delete your account?" });
    await expect(dialog).toContainText("Your Pro plan ends right away.");
    await expect(dialog).toContainText("Files and chats on this computer stay.");
    await expectInsideViewport(page, dialog, "the question");
    await page.waitForTimeout(300);
    await readable(page, "[role=alertdialog]");
    await shot(page, testInfo, `delete-question-${dark ? "dark" : "light"}`);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(server.asked, "nothing happens before the person agrees").toEqual([]);

    await button.click();
    await dialog.getByRole("button", { name: "Delete account" }).click();
    await expect(page.getByRole("alert")).toContainText("Couldn't delete your account. Try again, or write to privacy@tryzwork.app");
    expect(server.asked).toEqual([{ email: "ann@example.invalid" }]);
    await expect(page.getByText("ann@example.invalid").first()).toBeVisible();
    await readable(page, "main");
    await shot(page, testInfo, `delete-failed-${dark ? "dark" : "light"}`);
  });
}

test("web app: after deleting, the sign-in screen says so", async ({ page, baseURL }, testInfo) => {
  const server = await fakeServer(page, "free");
  server.works = true;
  // The app at its real web address, where nobody is signed in without our server saying so.
  await page.route(`${WEB}/**`, async (r) => {
    const { pathname, search } = new URL(r.request().url());
    return r.fulfill({ response: await r.fetch({ url: baseURL + pathname + search }) });
  });
  await page.goto(WEB);
  await page.getByTitle(/settings and account$/).click();
  await page.getByRole("menuitem", { name: /^Settings/ }).click();
  await page.getByRole("button", { name: "Account", exact: true }).click();
  await page.getByRole("button", { name: "Delete account" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Delete your account?" });
  await expect(dialog).toContainText("Your account, chats, group messages and connected apps");
  await expect(dialog, "there is no plan and no computer to talk about").not.toContainText(/plan|this computer/);
  await dialog.getByRole("button", { name: "Delete account" }).click();
  await expect(page.getByRole("heading", { name: "Your account is deleted" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Continue with Google" })).toBeVisible();
  await page.waitForTimeout(600);
  await shot(page, testInfo, "deleted");
  // Opened again, it's the usual sign-in screen.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Sign in to continue" })).toBeVisible();
  await page.unrouteAll({ behavior: "ignoreErrors" }); // files still on their way
});
