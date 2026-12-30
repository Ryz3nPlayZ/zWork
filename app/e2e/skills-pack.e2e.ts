// THE-155 item 2: the Small business pack on the Skills page adds a plugin's
// skills in one go. The pack list is the real backend's; adding and removing
// go through stand-ins for the backend's store calls, so the test needs no
// internet (the real install is covered by Rust tests and a manual run).
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, expectInsideViewport, openApp, openSettings, shot } from "./helpers";

const REPO = "anthropics/knowledge-work-plugins";

/** Stand-ins for install, remove and the installed list, sharing one state. */
async function fakeStore(page: Page, opts: { taken?: string; holdMs?: number } = {}) {
  const installed = new Map<string, Record<string, unknown>>();
  let shelf: { pack: { skills: { id: string; name: string }[] } } | null = null;
  let removes = 0;
  await page.route("**/api/skills/store/shelf", async (route) => {
    const res = await route.fetch();
    shelf = await res.json();
    await route.fulfill({ response: res, json: shelf });
  });
  await page.route("**/api/skills", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    body.skills = [...body.skills, ...installed.values()];
    await route.fulfill({ response: res, json: body });
  });
  // Progress the real backend reports while the install runs: one skill per 300ms.
  let done = 0;
  let running = false;
  let last: { added: string[]; failed: { name: string; error: string }[] } | null = null;
  await page.route("**/api/skills/store/pack/progress", (route) =>
    route.fulfill({ json: { done, total: shelf?.pack.skills.length ?? 16, running, last } }),
  );
  await page.route("**/api/skills/store/pack/install", async (route) => {
    done = 0;
    running = true;
    last = null;
    for (let i = 0; i < 5; i++) {
      await new Promise((r) => setTimeout(r, 300));
      done++;
    }
    await new Promise((r) => setTimeout(r, opts.holdMs ?? 1200)); // time to see and check "Adding 5 of N"
    done = shelf!.pack.skills.length;
    const added: string[] = [];
    const failed: { name: string; error: string }[] = [];
    for (const s of shelf!.pack.skills) {
      if (s.name === opts.taken) {
        failed.push({ name: s.name, error: "skill_name_taken" });
        continue;
      }
      installed.set(s.name, { slug: s.name, name: s.name, description: `${s.name} playbook`, source: "user", store_id: s.id });
      added.push(s.name);
    }
    running = false;
    last = { added, failed };
    await route.fulfill({ json: last });
  });
  await page.route("**/api/skills/store/detail**", async (route) => {
    const id = new URL(route.request().url()).searchParams.get("id")!;
    const name = id.split("/").pop()!;
    await route.fulfill({
      json: { id, name, description: `${name} playbook`, license: null, source: REPO, url: "", instructions: "# Steps", truncated: false, files: [], scripts: 0, installed: installed.has(name) ? { source: "user", from_store: true } : null },
    });
  });
  await page.route("**/api/skills/store/remove", async (route) => {
    installed.delete(route.request().postDataJSON().name);
    last = null; // the backend forgets the report once a pack skill is removed
    removes++;
    await route.fulfill({ json: { ok: true } });
  });
  return { removes: () => removes, installed };
}

async function openSkills(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: "Skills", exact: true }).first().click();
  // The pack sits under the Small business kind of skills.
  await page.getByRole("button", { name: "Small business", exact: true }).click();
}

for (const dark of [false, true]) {
  test(`the small business pack adds and removes in one go (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 760, height: 600 });
    const store = await fakeStore(page);
    await openApp(page, { dark });
    await openSkills(page);

    const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
    await expect(pack).toBeVisible();
    const chips = pack.getByRole("list", { name: /Skills in the small business pack/ }).getByRole("button");
    const total = await chips.count();
    expect(total).toBeGreaterThanOrEqual(10);
    await expect(pack.getByText("Each skill adds a one-line note to every chat")).toBeVisible();
    const add = pack.getByRole("button", { name: `Add all ${total}` });
    // Below the kinds of skills in a short window; it scrolls fully into view.
    await add.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, add, "Add all");
    await shot(page, testInfo, "pack before");

    const axe = await new AxeBuilder({ page })
      .include("[aria-labelledby=pack-title]")
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);

    await add.click();
    await expect(pack.getByRole("button", { name: "Adding" })).toBeDisabled();
    // One request adds the whole pack; the button counts up while it runs.
    await expect(pack.getByRole("button", { name: `Adding 5 of ${total}` })).toBeVisible();
    await expect(pack.getByRole("progressbar", { name: "Adding the small business pack" })).toHaveAttribute("aria-valuenow", "5");
    await shot(page, testInfo, "pack adding");
    await expect(pack.getByText("Added", { exact: true })).toBeVisible();
    expect(store.installed.size).toBe(total);
    // The pack's skills stay in the pack instead of filling "Added by you".
    await expect(page.getByRole("heading", { name: "Added by you" })).toHaveCount(0);
    await shot(page, testInfo, "pack added");

    // A chip opens that skill's own page.
    await chips.filter({ hasText: "Invoice chase" }).click();
    await expect(page.getByRole("heading", { name: "Invoice chase", level: 1 })).toBeVisible();
    await page.locator("button", { has: page.locator("svg.lucide-chevron-left") }).filter({ hasText: "Skills" }).click();

    await pack.getByRole("button", { name: "Remove all" }).click();
    const dialog = page.getByRole("alertdialog");
    await expect(dialog).toContainText("Remove the small business pack?");
    await page.waitForTimeout(400); // let it finish fading in for the screenshot
    await shot(page, testInfo, "remove asks first");
    await dialog.getByRole("button", { name: "Remove" }).click();
    await expect(pack.getByRole("button", { name: `Add all ${total}` })).toBeVisible();
    expect(store.removes()).toBe(total);
  });
}

test("a pack skill whose name is taken is reported and the rest still go in", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 720, height: 560 });
  await fakeStore(page, { taken: "invoice-chase" });
  await openApp(page);
  await openSkills(page);
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  await pack.getByRole("button", { name: /^Add all/ }).click();
  await expect(pack.getByRole("alert")).toContainText("1 skill wasn't added (Invoice chase)");
  await expect(pack.getByRole("alert")).toContainText("You already have a skill called Invoice chase");
  await expect(pack.getByRole("button", { name: "Add the other 1" })).toBeVisible();
  await expect(pack.getByRole("button", { name: "Remove all" })).toBeVisible();
  await expect(pack.getByRole("button", { name: "Accounts payable" })).toBeVisible();
  await pack.getByRole("alert").scrollIntoViewIfNeeded();
  await shot(page, testInfo, "pack partly added");
});

test("leaving Skills mid-install and coming back still shows it adding, then added", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 760, height: 600 });
  const store = await fakeStore(page, { holdMs: 5000 });
  await openApp(page, { dark: true });
  await openSkills(page);
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  const add = pack.getByRole("button", { name: /^Add all/ });
  const total = Number((await add.textContent())!.match(/\d+/)![0]);
  await add.click();
  await expect(pack.getByRole("button", { name: `Adding 5 of ${total}` })).toBeVisible();

  // The page unmounts while the install keeps going in the backend.
  await page.getByRole("button", { name: "Back to chat" }).click();
  await expect(pack).toHaveCount(0);
  await openSkills(page);

  // Back on Skills: no "Add all" to click twice, the count picks up where it is.
  await expect(pack.getByRole("button", { name: `Adding 5 of ${total}` })).toBeDisabled();
  await expect(pack.getByRole("button", { name: /^Add all/ })).toHaveCount(0);
  const bar = pack.getByRole("progressbar", { name: "Adding the small business pack" });
  await expect(bar).toHaveAttribute("aria-valuenow", "5");
  await shot(page, testInfo, "pack adding after reopen");
  // When the backend finishes, the reopened page notices without a request of its own.
  await expect(pack.getByText("Added", { exact: true })).toBeVisible({ timeout: 10_000 });
  await expect(bar).toHaveCount(0);
  expect(store.installed.size).toBe(total);
});

test("coming back after an install finished still says which skills weren't added", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 720, height: 560 });
  await fakeStore(page, { taken: "invoice-chase", holdMs: 2500 });
  await openApp(page, { dark: true });
  await openSkills(page);
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  await pack.getByRole("button", { name: /^Add all/ }).click();
  await expect(pack.getByRole("button", { name: /^Adding/ })).toBeVisible();

  // Leave while it runs and come back after it finished: no request of this
  // page saw the result, the backend's last report has it.
  await page.getByRole("button", { name: "Back to chat" }).click();
  await expect(pack).toHaveCount(0);
  await page.waitForTimeout(4000);
  await openSkills(page);
  await expect(pack.getByRole("alert")).toContainText("1 skill wasn't added (Invoice chase)");
  await expect(pack.getByRole("button", { name: "Add the other 1" })).toBeVisible();
  await pack.getByRole("alert").scrollIntoViewIfNeeded();
  await shot(page, testInfo, "pack result after reopen");

  // Once the pack is removed the old report is gone too.
  await pack.getByRole("button", { name: "Remove all" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove" }).click();
  await expect(pack.getByRole("button", { name: /^Add all/ })).toBeVisible();
  await expect(pack.getByRole("alert")).toHaveCount(0);
  await page.getByRole("button", { name: "Back to chat" }).click();
  await openSkills(page);
  await expect(pack.getByRole("button", { name: /^Add all/ })).toBeVisible();
  await expect(pack.getByRole("alert")).toHaveCount(0);
});

// THE-260: three of the pack's skills are zWork's own and come with the app,
// so this one uses the real backend from start to finish, without internet.
test("one of zWork's own pack skills can be read, added, used with / and removed", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 720, height: 560 });
  await openApp(page, { dark: true });
  await openSkills(page);
  const pack = page.locator("section").filter({ has: page.getByRole("heading", { name: "Small business pack" }) });
  for (const name of ["Plan first", "Questionnaire", "Handover note"]) {
    await expect(pack.getByRole("button", { name, exact: true })).toBeVisible();
  }
  await pack.getByRole("button", { name: "Plan first", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Plan first", level: 1 })).toBeVisible();
  await expect(page.getByText("Made for zWork")).toBeVisible();
  await expect(page.getByText(/A big job done the wrong way costs more/)).toBeVisible();
  await expect(page.getByRole("link", { name: /zWork/ })).toHaveAttribute("href", /office-skills\/plan-first$/);
  await page.waitForTimeout(400); // let it finish fading in for the screenshot
  await shot(page, testInfo, "own skill page");

  await page.getByRole("button", { name: /^Add/ }).click();
  await expect(page.getByText("Added", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Back to chat" }).click();
  await composer(page).fill("/plan");
  await expect(page.getByRole("option", { name: /plan-first/ })).toBeVisible();
  await shot(page, testInfo, "own skill in the slash menu");
  await composer(page).fill("");

  await openSkills(page);
  await pack.getByRole("button", { name: "Plan first", exact: true }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove" }).click();
  await expect(page.getByRole("button", { name: /^Add/ })).toBeVisible();
});
