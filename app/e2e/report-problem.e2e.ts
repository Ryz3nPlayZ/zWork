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
    const sendIt = dialog.getByRole("button", { name: "Send report" });
    await expect(sendIt).toBeDisabled();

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
    await page.getByText("Wrong", { exact: true }).click();
    await expect(page.getByText("Rent is due on the 31st of February.")).toBeVisible();
    const cut = await page.locator("table").evaluate((t) => t.getBoundingClientRect().right - t.parentElement!.getBoundingClientRect().right);
    expect(cut, "the table is wider than its box").toBeLessThanOrEqual(1);
  });
}
