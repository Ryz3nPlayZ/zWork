// Team-only models (THE-168): someone on the zWork team redeems a team code
// on the Plan page, the team models show up in the model menu, and the first
// pick asks them to accept a one-time notice about NVIDIA's trial service.
// Real UI and backend; zWork Cloud's team calls are stood in for, since the
// test has no cloud account.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const CODE = "team-0123456789abcdef";
const TEAM_MODELS = [
  { id: "zwork-team-kimi", name: "Kimi K3.1 Pro" },
  { id: "zwork-team-glm", name: "GLM 5.3 Flash" },
];

/** Waits for fades and slides to finish, so a screenshot shows what a person sees. */
async function settled(page: Page) {
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity),
  );
}

/** The account as zWork Cloud returns it. */
const account = (team: { accepted: boolean } | null) => ({
  user_id: "local-dev",
  email: "dev@zwork.local",
  name: "Local Dev",
  tier: "free",
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
  team_access: !!team,
  team_accepted: !!team?.accepted,
  team_models: team ? TEAM_MODELS : [],
});

/** zWork Cloud's team endpoints: one good code, and the notice being accepted. */
async function fakeCloudTeam(page: Page) {
  const accepted: string[] = [];
  await page.route("**/api/team/redeem", async (route) => {
    const { code } = route.request().postDataJSON();
    if (code.trim().toLowerCase() !== CODE) {
      await route.fulfill({ status: 403, body: "invalid_access_code" });
      return;
    }
    await route.fulfill({ json: account({ accepted: false }) });
  });
  await page.route("**/api/team/accept", async (route) => {
    accepted.push(route.request().method());
    await route.fulfill({ json: account({ accepted: true }) });
  });
  return accepted;
}

/** The hosted models need a zWork sign-in; give the test engine a stand-in one. */
async function signInEngine(request: APIRequestContext, token: string) {
  await request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: token } } });
}

async function openPlan(page: Page) {
  await page.keyboard.press("ControlOrMeta+k");
  await page.getByRole("dialog", { name: "Search" }).getByRole("combobox").fill("Upgrade plan");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Redeem access code" })).toBeVisible();
}

const modelMenu = (page: Page) => page.getByRole("listbox").first();

for (const dark of [false, true]) {
  test(`a team code adds the team models, and the first pick asks once (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    test.setTimeout(60_000);
    await signInEngine(request, "e2e-stand-in");
    try {
      await openApp(page, { dark });
      const accepted = await fakeCloudTeam(page);

      // No team access: no team models.
      await page.getByRole("button", { name: /E2E model/ }).first().click();
      await expect(modelMenu(page).getByRole("option", { name: /Kimi/ })).toHaveCount(0);
      await page.keyboard.press("Escape");

      await openPlan(page);
      await page.getByRole("button", { name: "Redeem access code" }).click();
      const box = page.getByLabel("Access code");

      // A wrong code says so and changes nothing.
      await box.fill("team-wrong");
      await page.getByRole("button", { name: "Redeem", exact: true }).click();
      await expect(page.getByText("That access code is not valid on this server.")).toBeVisible();

      // Codes are read without caring about case or stray spaces.
      await box.fill(` ${CODE.toUpperCase()} `);
      await page.getByRole("button", { name: "Redeem", exact: true }).click();
      await expect(page.getByRole("status").getByText("Team models are now in your model menu.")).toBeVisible();
      await settled(page);
      await shot(page, testInfo, "plan-after-team-code");

      // The team models are in the menu, marked as team only.
      await page.getByRole("button", { name: /^New chat/ }).first().click();
      await page.getByRole("button", { name: /E2E model/ }).first().click();
      const kimi = modelMenu(page).getByRole("option", { name: /Kimi K3\.1 Pro/ });
      await expect(kimi).toBeVisible({ timeout: 15_000 });
      await expect(kimi).toContainText("Team only · for testing");
      await expect(modelMenu(page).getByRole("option", { name: /GLM 5\.3 Flash/ })).toBeVisible();
      await settled(page);
      await shot(page, testInfo, "model-menu-with-team-models");

      // Backing out of the notice leaves the model as it was.
      await kimi.click();
      const notice = page.getByRole("alertdialog", { name: "Before you use team models" });
      await expect(notice).toBeVisible();
      await expect(notice).toContainText("NVIDIA may use what you send them to train its models");
      // It sits in the middle of the window, not trapped inside the composer.
      const nb = (await notice.boundingBox())!;
      expect(Math.abs(nb.x + nb.width / 2 - page.viewportSize()!.width / 2)).toBeLessThan(2);
      await settled(page);
      await shot(page, testInfo, "team-notice");
      const scan = await new AxeBuilder({ page }).include('[role="alertdialog"]').withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
      expect(scan.violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target} ${n.failureSummary}`))).toEqual([]);
      await notice.getByRole("button", { name: "Cancel" }).click();
      await expect(notice).toHaveCount(0);
      await expect(page.getByRole("button", { name: /E2E model/ }).first()).toBeVisible();
      expect(accepted).toEqual([]);

      // Accepting picks the model.
      await page.getByRole("button", { name: /E2E model/ }).first().click();
      await modelMenu(page).getByRole("option", { name: /Kimi K3\.1 Pro/ }).click();
      await notice.getByRole("button", { name: "I understand" }).click();
      await expect(page.getByRole("button", { name: /Kimi K3\.1 Pro/ }).first()).toBeVisible();
      expect(accepted).toEqual(["POST"]);

      // It only asks once.
      await page.getByRole("button", { name: /Kimi K3\.1 Pro/ }).first().click();
      await modelMenu(page).getByRole("option", { name: /GLM 5\.3 Flash/ }).click();
      await expect(page.getByRole("button", { name: /GLM 5\.3 Flash/ }).first()).toBeVisible();
      await expect(notice).toHaveCount(0);
      expect(accepted).toEqual(["POST"]);
    } finally {
      await signInEngine(request, "");
    }
  });
}

test("team models leave the menu when the account no longer lists them", async ({ page, request }) => {
  // The previous test left team models registered; a fresh start as an
  // account without team access takes them away again.
  await signInEngine(request, "e2e-stand-in");
  try {
    await openApp(page);
    await page.getByRole("button", { name: /E2E model/ }).first().click();
    await expect(modelMenu(page).getByRole("option", { name: /zWork/ }).first()).toBeVisible();
    await expect(modelMenu(page).getByRole("option", { name: /Kimi|GLM 5\.3/ })).toHaveCount(0);
    await expect
      .poll(async () => {
        const { custom_models } = await (await request.get(`${backend}/api/settings`, { headers })).json();
        return (custom_models as { id: string }[]).filter((m) => m.id.startsWith("zwork-team-")).length;
      })
      .toBe(0);
  } finally {
    await signInEngine(request, "");
  }
});
