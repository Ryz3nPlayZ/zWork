// "Report this reply": a harmful or wrong answer can be sent to the zWork team
// from the reply itself, without the question or the rest of the chat.
import { expect, test } from "./test";
import { expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

for (const dark of [false, true]) {
  test(`a reply can be reported from under it (${dark ? "dark, short" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    await openApp(page, { dark });
    await send(page, "Hello, this is my private question.");
    await waitForTurnEnd(page);
    const open = page.getByRole("button", { name: "Report this reply" });
    await open.click();
    const dialog = page.getByRole("dialog", { name: "Report this reply" });
    await expect(dialog).toContainText("Your question and the rest of the chat stay here.");
    await expectInsideViewport(page, dialog, "the report form");
    await dialog.getByText("Wrong", { exact: true }).click();

    // The server says no: the form stays, with the note still in it.
    await dialog.getByLabel(/Note/).fill("[e2e:refuse]");
    await dialog.getByRole("button", { name: "Send report" }).click();
    await expect(dialog.getByRole("alert")).toContainText("Try again");
    await expect(dialog.getByLabel(/Note/)).toHaveValue("[e2e:refuse]");
    await shot(page, testInfo, `report-form-${dark ? "dark" : "light"}`);

    await dialog.getByLabel(/Note/).fill("The date is wrong.");
    await dialog.getByRole("button", { name: "Send report" }).click();
    const done = page.getByRole("dialog", { name: "Report sent" });
    await expect(done).toContainText("ZW-E2EOK2");
    await shot(page, testInfo, `report-sent-${dark ? "dark" : "light"}`);
    await done.getByRole("button", { name: "Done" }).click();
    await expect(done).toHaveCount(0);
  });
}
