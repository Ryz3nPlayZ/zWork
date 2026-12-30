// Cleanup: Models opens on "zWork picks for you" with your own models still
// listed and the developer-style setup under Advanced; Appearance shows the
// theme grid and keeps colors, wallpaper and saved themes under More.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 720, height: 560 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;

  test(`Models: simple by default, your own model still listed (${label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(90_000);
    const settings = await (await request.get(`${backend}/api/settings`, { headers })).json();
    const base = settings.custom_models.find((m: { id: string }) => m.id === "e2e").base_url_override;
    const made = await request.post(`${backend}/api/custom-models`, {
      headers,
      data: { name: "My own model", shape: "openai", credential: "ollama", model_id: "e2e-own-model", base_url_override: base },
    });
    const ownId: string = (await made.json()).id;
    try {
      await page.setViewportSize(size);
      await openApp(page, { dark });
      await openSettings(page);
      await page.getByRole("button", { name: /^Models/ }).click();

      await expect(page.getByRole("heading", { name: "Models", level: 2 })).toBeVisible();
      await expect(page.getByText("zWork picks the right model for each job.")).toBeVisible();
      // The model they added is right there, without opening anything.
      await expect(page.getByText("My own model", { exact: true })).toBeVisible();
      // Developer wording is gone, and nothing about adding one is shown yet.
      const advanced = page.getByRole("button", { name: /^Advanced/ });
      await expect(advanced).toHaveAttribute("aria-expanded", "false");
      await expect(page.getByRole("button", { name: "Add model" })).toBeHidden();
      for (const word of [/150\+/, /Base URL/, /Endpoint/, /Claude Code sign-in/, /Chat Completions/]) {
        await expect(page.getByText(word).first()).toBeHidden();
      }
      await shot(page, testInfo, `models-default-${dark ? "dark" : "light"}`);

      await advanced.click();
      await expect(advanced).toHaveAttribute("aria-expanded", "true");
      await expect(page.getByText("Use the API key from Claude Code")).toBeVisible();
      await page.getByRole("button", { name: "Add model" }).click();
      await expect(page.getByRole("button", { name: /More options/ })).toBeVisible();
      await page.getByRole("button", { name: /More options/ }).click();
      await expect(page.getByText("Connection style")).toBeVisible();
      await expect(page.getByRole("option", { name: "OpenAI style (chat)" })).toHaveCount(1);
      await expect(page.getByText(/Base URL|Endpoint/).first()).toBeHidden();
      await shot(page, testInfo, `models-advanced-${dark ? "dark" : "light"}`);
      await page.getByRole("button", { name: "Cancel" }).click();

      // Editing one you added still works; the form opens by itself.
      await page.getByRole("button", { name: "Edit" }).last().click();
      await expect(page.getByRole("heading", { name: "Edit model" })).toBeVisible();
      await expectInsideViewport(page, page.getByRole("heading", { name: "Edit model" }), "edit form");
      // The Advanced header closes the open form, and aria-expanded stays truthful.
      await advanced.click();
      await expect(page.getByRole("heading", { name: "Edit model" })).toBeHidden();
      await expect(advanced).toHaveAttribute("aria-expanded", "false");

      // Delete the model they added, from the list.
      await page.getByRole("button", { name: "Delete" }).last().click();
      await expect(page.getByText("My own model", { exact: true })).toHaveCount(0);
    } finally {
      await request.delete(`${backend}/api/custom-models/${ownId}`, { headers });
    }
  });

  test(`Appearance: theme grid first, the rest under More, saved theme applies (${label})`, async ({ page }, testInfo) => {
    test.setTimeout(90_000);
    await page.setViewportSize(size);
    // Always start light, so applying a dark theme and reloading proves the saved look is what comes back.
    await openApp(page, { dark: false });
    await openSettings(page);
    await page.getByRole("button", { name: /^Appearance/ }).click();
    await expect(page.locator("html")).toHaveClass(/light/);

    await expect(page.getByRole("button", { name: "Light", exact: true })).toBeVisible();
    const more = page.getByRole("button", { name: /^More Colors/ });
    await expect(more).toHaveAttribute("aria-expanded", "false");
    for (const t of ["Wallpaper", "Dithering", "Import and export", "Saved themes", "More palettes"]) {
      await expect(page.getByText(t, { exact: true }).first()).toBeHidden();
    }
    await shot(page, testInfo, `appearance-default-${dark ? "dark" : "light"}`);

    await more.click();
    await expect(more).toHaveAttribute("aria-expanded", "true");
    for (const t of ["Saved themes", "More palettes", "Colors"]) {
      await expect(page.getByText(t, { exact: true }).first()).toBeVisible();
    }
    await expect(page.getByRole("heading", { name: "Wallpaper" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Dithering" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Import and export" })).toBeVisible();

    // Pick a dark preset, save it, go back to Light, then apply the saved one from inside the fold.
    const html = page.locator("html");
    await page.getByRole("button", { name: "Night", exact: true }).first().click();
    await expect(html).toHaveClass(/dark/);
    await page.getByRole("button", { name: "Save current" }).click();
    await page.getByLabel("Theme name").fill("My look");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    const saved = page.getByRole("button", { name: "My look", exact: true });
    await expect(saved).toBeVisible();
    await page.getByRole("button", { name: "Light", exact: true }).first().click();
    await expect(html).toHaveClass(/light/);
    await saved.click();
    await expect(html).toHaveClass(/dark/);
    await expect(page.getByRole("status")).toContainText("Applied “My look”");

    // The stored look still applies after a reload, with the fold closed again.
    await page.reload();
    await expect(html).toHaveClass(/dark/);
    await openSettings(page);
    await page.getByRole("button", { name: /^Appearance/ }).click();
    await expect(page.getByRole("button", { name: /^More Colors/ })).toHaveAttribute("aria-expanded", "false");
    await page.getByRole("button", { name: /^More Colors/ }).click();
    await expect(page.getByRole("button", { name: "My look", exact: true })).toBeVisible();
    await shot(page, testInfo, `appearance-more-${dark ? "dark" : "light"}`);
  });
}

test("Settings search opens a closed fold and flashes the setting inside it", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await openApp(page);
  await openSettings(page);
  const search = page.getByRole("searchbox", { name: "Search settings" });

  await search.fill("wallpaper");
  await page.getByRole("button", { name: /Wallpaper/ }).first().click();
  const heading = page.getByRole("heading", { name: "Wallpaper", level: 3 });
  await expect(heading).toBeVisible();
  await expect(heading).toHaveClass(/setting-flash/);
  await expect(page.getByRole("button", { name: /^More Colors/ })).toHaveAttribute("aria-expanded", "true");

  await search.fill("key from Claude Code");
  await page.getByRole("button", { name: /Use the API key from Claude Code/ }).first().click();
  await expect(page.getByRole("switch", { name: "Use the API key from Claude Code" })).toBeVisible();
  await expect(page.locator(".setting-flash")).toHaveCount(1);
  await expect(page.getByRole("button", { name: /^Advanced/ })).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByText("Your Claude login is never used.", { exact: false })).toBeVisible();
  await shot(page, testInfo, "claude-code-key-switch");
});

test("Connected apps still opens, and its add dialog reads in plain words", async ({ page }) => {
  test.setTimeout(60_000);
  await openApp(page);
  await openSettings(page);
  await page.getByRole("button", { name: /^Connected apps/ }).click();
  await expect(page.getByRole("heading", { name: "Connected apps", level: 2 })).toBeVisible();
  await page.getByRole("button", { name: "Add server" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Add a connector" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("Web address").first()).toBeVisible();
  await expect(dialog.getByText(/stdio|JSON/)).toHaveCount(0);
});

test("Adding a Z.AI Coding Plan model says which z.ai key it needs (dark, short window)", async ({ page }) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 720, height: 560 });
  await openApp(page, { dark: true });
  await openSettings(page);
  await page.getByRole("button", { name: /^Models/ }).click();
  await page.getByRole("button", { name: /^Advanced/ }).click();
  await page.getByRole("button", { name: "Add model" }).click();
  const form = page.locator("section", { has: page.getByRole("heading", { name: "Add model" }) });
  const picker = form.getByText("Provider", { exact: true }).locator("xpath=../..").getByRole("button").first();
  const note = form.getByText(/Use a key made under API Keys → Personal Coding Plan/);

  // A standard z.ai key bills the balance, not the plan (#188), so the form says which key to use.
  await picker.click();
  await form.getByPlaceholder(/^Search \d+ providers/).fill("Z.AI Coding");
  await form.getByRole("button", { name: /^Z\.AI Coding Plan/ }).click();
  await expect(note).toBeVisible();

  // Any other provider: the note goes.
  await picker.click();
  await form.getByRole("button", { name: /^Another provider \(your own address\)/ }).click();
  await expect(note).toBeHidden();
});
