// "Report a problem" in Help: someone who is stuck can tell the zWork team what
// went wrong, and the owner reads it in the dashboard.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

async function readable(page: Page, where: string) {
  const { violations } = await new AxeBuilder({ page }).include(where).withTags(["wcag2a", "wcag2aa"]).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" | ")}`)).toEqual([]);
}

for (const dark of [false, true]) {
  test(`a problem can be reported from Help (${dark ? "dark, short" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    await openApp(page, { dark });
    await page.getByTitle(/settings and account$/).click();
    await page.getByRole("menuitem", { name: "Help & about" }).click();
    await expect(page.getByText("Guides", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Report", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Report a problem" });
    await expect(dialog).toContainText("Your messages, replies, files and keys are left out.");
    await expectInsideViewport(page, dialog, "the report form");
    const note = dialog.getByLabel("What went wrong?");
    await expect(dialog.getByRole("button", { name: "Send report" })).toBeDisabled();
    // The cursor is already there: what someone types first isn't lost.
    await page.keyboard.type("It just");
    await expect(note).toHaveValue("It just");
    const sendIt = dialog.getByRole("button", { name: "Send report" });

    // The server says no: the form stays, with the words still in it.
    await note.fill("[e2e:refuse]");
    await sendIt.click();
    await expect(dialog.getByRole("alert")).toContainText("Try again");
    await expect(note).toHaveValue("[e2e:refuse]");

    await note.fill("My invoice opens as an empty page.");
    await page.waitForTimeout(400);
    await readable(page, "[role=dialog]");
    await shot(page, testInfo, `problem-form-${dark ? "dark" : "light"}`);
    await sendIt.click();
    const done = page.getByRole("dialog", { name: "Report sent" });
    await expect(done).toContainText("ZW-E2EPR2");
    await done.getByRole("button", { name: "Done" }).click();
    await expect(done).toHaveCount(0);
    await shot(page, testInfo, `help-${dark ? "dark" : "light"}`);
  });

  test(`the owner reads what people reported (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const at = new Date(Date.now() - 3600_000).toISOString();
    await page.route("https://api.tryzwork.app/**", (route) => {
      const { pathname } = new URL(route.request().url());
      const body = pathname.endsWith("/admin/reports")
        ? {
            reports: [
              { code: "ZW-AAA222", kind: "problem", email: "ada@example.com", app_version: "0.8.9", os: "windows", report: { note: "My invoice opens as an empty page. " + "It worked last week. ".repeat(12) }, created_at: at },
              { code: "ZW-BBB333", kind: "reply", email: "ada@example.com", app_version: "0.8.9", os: "windows", report: { reason: "wrong", note: "", reply: "Rent is due on the 31st of February.", model: "e2e" }, created_at: at },
              { code: "ZW-CCC444", kind: "logs", email: null, app_version: "0.8.7", os: "macos", report: null, created_at: at },
              { code: "ZW-DDD555", kind: "problem", email: null, app_version: "0.8.9", os: "macos", report: { note: "Google says yes, zWork stays here.", email: "bo@example.com", where: "sign-in" }, created_at: at },
            ],
          }
        : pathname.includes("/admin/log-reports/ZW-AAA222")
          ? { files: [{ name: "problem.json", text: "{}" }, { name: "backend.log", text: "could not open invoice" }] }
          : { error: "not part of this test" };
      return route.fulfill({ status: "error" in body ? 503 : 200, json: body, headers: { "access-control-allow-origin": "*", "access-control-allow-headers": "*" } });
    });
    await page.addInitScript((isDark) => {
      sessionStorage.setItem("zwork:admin-token", "e2e");
      localStorage.setItem("zwork.theme", isDark ? "dark" : "light");
    }, dark);
    await page.goto("/admin#reports");
    await page.getByText(/^My invoice opens as an empty page/).first().click();
    await page.getByRole("button", { name: "Show logs" }).click();
    await expect(page.getByText("could not open invoice")).toBeVisible();
    await expect(page.getByText("Not signed in")).toBeVisible();
    await page.waitForTimeout(400);
    await readable(page, "table");
    await shot(page, testInfo, `reports-${dark ? "dark" : "light"}`);
    await page.getByText("Google says yes, zWork stays here.").first().click();
    await expect(page.getByText("sent from the sign-in screen")).toBeVisible();
    await expect(page.getByRole("link", { name: "Answer bo@example.com" })).toHaveAttribute("href", "mailto:bo@example.com?subject=Your%20zWork%20report%20ZW-DDD555");
    await shot(page, testInfo, `reports-answer-${dark ? "dark" : "light"}`);
    await page.getByText("Wrong", { exact: true }).click();
    await expect(page.getByText("Rent is due on the 31st of February.")).toBeVisible();
    const cut = await page.locator("table").evaluate((t) => t.getBoundingClientRect().right - t.parentElement!.getBoundingClientRect().right);
    expect(cut, "the table is wider than its box").toBeLessThanOrEqual(1);
  });
}

/** Reports go to the real server's address only when zWork's own engine is out; here they stop at this list. */
async function catchDirectReports(page: Page) {
  const sent: { app_version: string; os: string; files: { name: string; text: string }[] }[] = [];
  const headers = { "access-control-allow-origin": "*", "access-control-allow-headers": "*" };
  await page.route("https://api.tryzwork.app/api/logs/report", (route) => {
    if (route.request().method() === "POST") sent.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { code: "ZW-DRCT22" }, headers });
  });
  return sent;
}

for (const dark of [false, true]) {
  const look = dark ? "dark" : "light";

  test(`someone who can't sign in can report it and leave an address (${look})`, async ({ page }, testInfo) => {
    await page.addInitScript((isDark) => localStorage.setItem("zwork.theme", isDark ? "dark" : "light"), dark);
    await page.goto("/?preview=auth");
    await page.getByRole("button", { name: "Report a problem" }).click();
    const dialog = page.getByRole("dialog", { name: "Report a problem" });
    await page.keyboard.type("Google says yes, zWork stays here.");
    await dialog.getByLabel("Your email").fill("ada@example.com");
    const asked = page.waitForRequest("**/api/logs/send");
    await page.waitForTimeout(400);
    await readable(page, "[role=dialog]");
    await shot(page, testInfo, `problem-sign-in-${look}`);
    await dialog.getByRole("button", { name: "Send report" }).click();
    expect((await asked).postDataJSON()).toEqual({ note: "Google says yes, zWork stays here.", email: "ada@example.com", where: "sign-in" });
    await expect(page.getByRole("dialog", { name: "Report sent" })).toContainText("ZW-E2EPR2");
  });

  test(`a page that crashes says so in plain words and takes a report (${look})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    await openApp(page, { dark });
    let broken = true;
    await page.route("**/api/notes", (route) => (broken ? route.fulfill({ json: { notes: [null] } }) : route.continue()));
    await page.getByRole("button", { name: "Notes", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Something went wrong" })).toBeVisible();
    await expect(page.getByText(/undefined|null|TypeError/)).toHaveCount(0);
    await readable(page, "body");
    await shot(page, testInfo, `crash-screen-${look}`);
    const asked = page.waitForRequest("**/api/logs/send");
    await page.getByRole("button", { name: "Report a problem" }).click();
    await page.keyboard.type("I opened Notes.");
    await page.getByRole("button", { name: "Send report" }).click();
    expect((await asked).postDataJSON()).toMatchObject({ note: "I opened Notes.", where: "crash" });
    await page.getByRole("button", { name: "Done" }).click();
    broken = false;
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.getByRole("heading", { name: "Something went wrong" })).toHaveCount(0);
  });

  test(`a report gets through while the engine is down, and survives its return (${look})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    const sent = await catchDirectReports(page);
    await openApp(page, { dark });
    const engine = (url: URL) => url.hostname !== "api.tryzwork.app" && url.pathname.startsWith("/api/");
    await page.route(engine, (route) => route.abort("connectionrefused"));
    await page.getByRole("textbox").first().fill("Are you there?");
    await page.keyboard.press("Enter");
    const banner = page.getByText("Running Offline:");
    await expect(banner).toBeVisible({ timeout: 5_000 });
    await readable(page, ".border-warning\\/20");
    await shot(page, testInfo, `offline-report-${look}`);
    await page.getByRole("button", { name: "Report a problem" }).click();
    await page.keyboard.type("Nothing answers.");
    await page.getByRole("button", { name: "Send report" }).click();
    await expect(page.getByRole("dialog", { name: "Report sent" })).toContainText("ZW-DRCT22");
    expect(sent).toHaveLength(1);
    expect(sent[0].files.map((f) => ({ ...f, text: JSON.parse(f.text) }))).toEqual([{ name: "problem.json", text: { note: "Nothing answers.", where: "offline" } }]);
    expect(sent[0].os).toMatch(/^(windows|macos|linux)$/);
    await page.getByRole("button", { name: "Done" }).click();

    // The engine comes back while they write: the banner goes, their words stay.
    await page.getByRole("button", { name: "Report a problem" }).click();
    await page.keyboard.type("It also");
    await page.unroute(engine);
    await expect(banner).toBeHidden({ timeout: 30_000 });
    await expect(page.getByLabel("What went wrong?")).toHaveValue("It also");
  });
}
