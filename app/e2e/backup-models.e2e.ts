// THE-126: backup models. The person picks a backup in Settings > General;
// when their model is out of credit, the backup answers and the reply carries
// one plain line saying so, with the names they see in the app.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const SPARE_REPLY = "The spare model picked this one up."; // fake-model.mjs

for (const { dark, size } of [
  { dark: false, size: { width: 1280, height: 800 } },
  { dark: true, size: { width: 720, height: 560 } },
]) {
  const label = `${dark ? "dark" : "light"}, ${size.width}x${size.height}`;
  test(`a backup model answers when yours is out of credit (${label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(90_000);
    // A second model the person has connected, on the same fake server.
    const settings = await (await request.get(`${backend}/api/settings`, { headers })).json();
    const base = settings.custom_models.find((m: { id: string }) => m.id === "e2e").base_url_override;
    const made = await request.post(`${backend}/api/custom-models`, {
      headers,
      data: { name: "Spare model", shape: "openai", credential: "ollama", model_id: "e2e-spare-model", base_url_override: base },
    });
    const spareId: string = (await made.json()).id;

    try {
      await page.setViewportSize(size);
      await openApp(page, { dark });
      await openSettings(page);
      await page.getByRole("button", { name: /^General/ }).click();

      // The model new chats use isn't offered as its own backup.
      const add = page.getByRole("combobox", { name: "Add a backup model" });
      await add.scrollIntoViewIfNeeded();
      await expect(add.locator("option", { hasText: "E2E model" })).toHaveCount(0);
      await add.selectOption({ label: "Spare model" });

      const list = page.getByRole("list", { name: "Backup models" });
      await expect(list.getByRole("listitem")).toHaveText(["1Spare model"]);
      await expect(list.getByRole("button", { name: "Move Spare model up" })).toBeDisabled();
      await expectInsideViewport(page, list, "backup list");
      // Every connected model is in use now: say how to get more.
      await expect(page.getByText("Connect another model in Models to add more.")).toBeVisible();
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).backup_models)
        .toEqual([spareId]);
      await shot(page, testInfo, `backup-models-settings-${dark ? "dark" : "light"}`);
      // "Models" in that line goes to the Models page.
      await page.locator("p", { hasText: "Connect another model in" }).getByRole("button", { name: "Models" }).click();
      await expect(page.getByRole("heading", { name: "Models", level: 2 })).toBeVisible();

      // Back in chat, the chosen model is out of credit: the backup answers.
      await page.getByRole("button", { name: "Back to chat" }).click();
      await send(page, "[e2e:out-of-credit] hello");
      await expect(page.getByText(SPARE_REPLY).last()).toBeVisible({ timeout: 30_000 });
      await waitForTurnEnd(page);
      const note = page.getByText("E2E model is out of credit, so Spare model answered this one.");
      await expect(note).toBeVisible();
      await expectInsideViewport(page, note, "backup note");
      // Plain words only: no status codes or API ids.
      await expect(page.getByText(/402|e2e-spare-model|insufficient/i)).toHaveCount(0);
      await shot(page, testInfo, `backup-models-chat-${dark ? "dark" : "light"}`);

      // Removing it is one click and sticks.
      await openSettings(page);
      await page.getByRole("button", { name: /^General/ }).click();
      await page.getByRole("button", { name: "Remove Spare model" }).click();
      await expect(page.getByRole("list", { name: "Backup models" })).toHaveCount(0);
      await expect(page.getByRole("combobox", { name: "Add a backup model" })).toBeVisible();
      await expect
        .poll(async () => (await (await request.get(`${backend}/api/settings`, { headers })).json()).backup_models)
        .toEqual([]);
    } finally {
      await request.put(`${backend}/api/settings`, { headers, data: { backup_models: [] } });
      await request.delete(`${backend}/api/custom-models/${spareId}`, { headers });
    }
  });
}
