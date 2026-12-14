// "Add custom model" in the chat's model menu lands on the add-model form,
// whatever Settings page was open last. Before, it opened Settings on that
// last page, and the form sat inside a closed "Advanced" fold on Models.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 1100, height: 560 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;

  test(`Add custom model opens the add-model form (${label})`, async ({ page }, testInfo) => {
    test.setTimeout(60_000);
    await page.setViewportSize(size);
    await openApp(page, { dark });

    // Leave Settings on another page first.
    await openSettings(page);
    await page.getByRole("button", { name: /^Appearance/ }).click();
    await expect(page.getByRole("heading", { name: "Appearance", level: 2 })).toBeVisible();
    await page.getByRole("button", { name: "Back to chat" }).click();

    const addFromMenu = async () => {
      await page.getByRole("button", { name: /E2E model/ }).first().click();
      await page.getByRole("button", { name: "Add custom model" }).click();
      await expect(page.getByRole("heading", { name: "Models", level: 2 })).toBeVisible();
      await expect(page.getByRole("button", { name: /^Advanced/ })).toHaveAttribute("aria-expanded", "true");
      const form = page.getByRole("heading", { name: "Add model", level: 3 });
      await expect(form).toBeVisible();
      await expect(page.getByText("Provider", { exact: true }).first()).toBeVisible();
      await expectInsideViewport(page, form, "add-model form");
    };

    await addFromMenu();
    await shot(page, testInfo, `add-custom-model-${dark ? "dark" : "light"}`);

    // Close the form, go back, and ask again: it opens again, not just once.
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByRole("heading", { name: "Add model", level: 3 })).toBeHidden();
    await page.getByRole("button", { name: "Back to chat" }).click();
    await addFromMenu();
  });
}
