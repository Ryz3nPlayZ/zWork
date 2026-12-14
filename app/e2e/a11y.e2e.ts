// Accessibility scan (axe-core, WCAG 2.2 AA rules: contrast, names, roles,
// focus) on the screens people see most, in light and dark.
//
// Ratchet: what the scan found when this landed is in a11y-baseline.json,
// as a count per rule per screen. A new rule failing, or more elements
// failing a rule, fails the test. Repeated rows (chat list, menu items) count
// once per kind, so the number doesn't change with how many chats exist. Fewer is fine: when you fix some, refresh
// the baseline so it can't creep back:
//   UPDATE_BASELINE=1 npx playwright test a11y
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { composer, openApp, openSettings, removeCrew, seedHistory, send, shot, waitForTurnEnd } from "./helpers";

type Counts = Record<string, number>;
const baselinePath = fileURLToPath(new URL("./a11y-baseline.json", import.meta.url));
const baseline: Record<string, Counts> = JSON.parse(readFileSync(baselinePath, "utf8"));

const screens: Array<{ name: string; dark: boolean; go: (page: Page) => Promise<void>; scope?: string }> = [];
for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";
  screens.push(
    { name: `start/${theme}`, dark, go: async () => {} },
    {
      name: `chat/${theme}`,
      dark,
      go: async (page) => {
        await send(page, "[e2e:long] Give me the plan.");
        await expect(page.getByText("That is the end of the long answer.")).toBeVisible({ timeout: 30_000 });
        await waitForTurnEnd(page);
      },
    },
    {
      name: `settings/${theme}`,
      dark,
      go: async (page) => {
        await openSettings(page);
        await page.getByRole("button", { name: /^Appearance/ }).click();
        await page.getByRole("button", { name: /^More Colors/ }).click(); // scan the folded part too
        await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity));
      },
    },
    {
      name: `group-members/${theme}`,
      dark,
      scope: '[role="dialog"]',
      go: async (page) => {
        const port = process.env.E2E_BACKEND_PORT || 8799;
        for (const name of ["A11y Helper", "A11y Second"]) {
          const res = await page.request.post(`http://127.0.0.1:${port}/api/crew`, {
            headers: { "x-zwork-token": process.env.E2E_TOKEN || "e2e" },
            data: { name, instructions: "Checks the group members sheet." },
          });
          expect(res.ok()).toBe(true);
        }
        await page.getByRole("button", { name: "Crew", exact: true }).click();
        await page.getByRole("button", { name: "New group chat" }).click();
        await page.getByRole("dialog", { name: "New group chat" }).getByRole("checkbox", { name: "A11y Helper" }).check({ force: true });
        await page.getByRole("dialog", { name: "New group chat" }).getByRole("button", { name: "Start chat" }).click();
        await page.getByRole("button", { name: /^Group members:/ }).click();
        await expect(page.getByRole("dialog", { name: "Group members" })).toBeVisible();
        await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity));
      },
    },
    {
      name: `group-dialog/${theme}`,
      dark,
      // The page behind a dialog is dimmed and inert; scan the dialog itself.
      scope: '[role="dialog"]',
      go: async (page) => {
        const port = process.env.E2E_BACKEND_PORT || 8799;
        const res = await page.request.post(`http://127.0.0.1:${port}/api/crew`, {
          headers: { "x-zwork-token": process.env.E2E_TOKEN || "e2e" },
          data: { name: "A11y Helper", instructions: "Checks the group chat dialog." },
        });
        expect(res.ok()).toBe(true);
        await page.getByRole("button", { name: "Crew", exact: true }).click();
        await page.getByRole("button", { name: "New group chat" }).click();
        const dialog = page.getByRole("dialog", { name: "New group chat" });
        await dialog.getByRole("checkbox", { name: "A11y Helper" }).check({ force: true });
        // Scan the settled dialog, not its fade-in.
        await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity));
      },
    },
    {
      name: `group-thread/${theme}`,
      dark,
      // The thread itself; the sidebar around it is scanned on the other screens.
      scope: '[data-testid="group-thread"]',
      go: async (page) => {
        await startA11yGroup(page);
        await send(page, "@A11y Helper [e2e:paras] hi");
        await expect(page.getByTestId("group-thread").getByText("Third and last one.")).toBeVisible({ timeout: 30_000 });
        await waitForTurnEnd(page);
      },
    },
    {
      name: `group-picker/${theme}`,
      dark,
      scope: '[role="listbox"][aria-label="Members"]',
      go: async (page) => {
        await startA11yGroup(page);
        await composer(page).fill("@");
        await expect(page.getByRole("listbox", { name: "Members" })).toBeVisible();
        await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity));
      },
    },
  );
}

/** Two members and a group chat with them, made the way a person does. */
async function startA11yGroup(page: Page) {
  const port = process.env.E2E_BACKEND_PORT || 8799;
  for (const name of ["A11y Helper", "A11y Orla"]) {
    const res = await page.request.post(`http://127.0.0.1:${port}/api/crew`, {
      headers: { "x-zwork-token": process.env.E2E_TOKEN || "e2e" },
      data: { name, instructions: "Checks the group chat." },
    });
    expect(res.ok()).toBe(true);
  }
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  for (const n of ["A11y Helper", "A11y Orla"]) {
    await dialog.getByRole("checkbox", { name: n }).check({ force: true });
    await expect(dialog.getByRole("checkbox", { name: n })).toBeChecked();
  }
  await dialog.getByRole("button", { name: "Start chat" }).click();
  await expect(page.getByTestId("group-empty")).toBeVisible();
}

test.afterEach(({ request }) => removeCrew(request, ["A11y Helper", "A11y Second", "A11y Orla"]));

for (const screen of screens) {
  test(`a11y: ${screen.name}`, async ({ page }, testInfo) => {
    await openApp(page, { dark: screen.dark });
    await seedHistory(page);
    await screen.go(page);
    await shot(page, testInfo, screen.name.replace("/", "-"));

    const builder = new AxeBuilder({ page });
    if (screen.scope) builder.include(screen.scope);
    const results = await builder
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    // One count per kind of element: list rows differ only by :nth-child.
    const kinds = (v: (typeof results.violations)[number]) =>
      [...new Set(v.nodes.map((n) => n.target.join(" ").replace(/:nth-child\(\d+\)/g, "")))];
    const found: Counts = {};
    for (const v of results.violations) found[v.id] = kinds(v).length;
    console.log(`a11y ${screen.name}: ${JSON.stringify(found)}`);
    await testInfo.attach("axe-violations.json", {
      body: JSON.stringify(results.violations.map((v) => ({ id: v.id, help: v.help, nodes: v.nodes.map((n) => n.target.join(" ")) })), null, 2),
      contentType: "application/json",
    });

    if (process.env.UPDATE_BASELINE) {
      const all = JSON.parse(readFileSync(baselinePath, "utf8"));
      all[screen.name] = found;
      writeFileSync(baselinePath, JSON.stringify(all, null, 2) + "\n");
      return;
    }

    const known = baseline[screen.name] ?? {};
    const worse = Object.entries(found)
      .filter(([id, n]) => n > (known[id] ?? 0))
      .map(([id, n]) => {
        const v = results.violations.find((x) => x.id === id)!;
        return `${id}: ${n} kind(s) of element, baseline ${known[id] ?? 0}. ${v.help}. First: ${v.nodes[0]?.target.join(" ")}`;
      });
    expect(worse, `New accessibility problems on ${screen.name}. Found: ${JSON.stringify(found)}`).toEqual([]);
  });
}

// The model menu is checked whole and strictly (no baseline): every row,
// the effort control and its hint, "Add custom model", at rest and with the
// pointer on the selected row, where the hover highlight meets the selected fill.
// Known, not yet fixed: the listbox has no name and also holds the effort
// radios and plain buttons. Fixing that means restructuring the menu's roles.
const MODEL_MENU_KNOWN = ["aria-input-field-name", "aria-required-children"];
for (const dark of [false, true]) {
  const theme = dark ? "dark" : "light";
  test(`a11y: open model menu/${theme}`, async ({ page }, testInfo) => {
    await openApp(page, { dark });
    await page.getByRole("button", { name: /E2E model/ }).click();
    const menu = page.getByRole("listbox").first();
    await expect(menu.getByText("Higher effort thinks longer")).toBeVisible();
    const scan = async (when: string) => {
      const r = await new AxeBuilder({ page })
        .include('[role="listbox"]')
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      const problems = r.violations
        .filter((v) => !MODEL_MENU_KNOWN.includes(v.id))
        .flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")} ${n.failureSummary}`));
      expect(problems, `Model menu ${when} (${theme})`).toEqual([]);
    };
    // Axe reads colors mid-animation, so wait for the menu (and later the hover highlight) to land.
    const settled = () => page.waitForFunction(() =>
      document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getTiming().iterations === Infinity));
    await settled();
    await scan("at rest");
    await shot(page, testInfo, `model-menu-${theme}`);
    const selected = menu.getByRole("option", { selected: true });
    const fill = () => selected.evaluate((el) => getComputedStyle(el).backgroundColor);
    const restFill = await fill();
    await selected.hover();
    await settled();
    // The selected row keeps its fill on hover rather than going blank.
    expect(await fill()).toBe(restFill);
    expect(restFill).not.toBe("rgba(0, 0, 0, 0)");
    // ...and the hover highlight doesn't stack on it (together they fail AA in some themes).
    await expect(menu.locator("[data-glide-highlight]")).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await scan("hovering the selected row");
    await shot(page, testInfo, `model-menu-hover-${theme}`);
  });
}

// Keeps the reply text in the import graph so a renamed reply fails loudly here too.
void REPLIES;
