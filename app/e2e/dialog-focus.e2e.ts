// Keyboard use of the shared dialog: focus stays inside while it is open and
// goes back to the button that opened it. Every dialog built on Dialog
// (new project, scheduled tasks, connectors, file preview) shares this.
import { expect, test } from "./test";
import { openApp, shot } from "./helpers";

test("Tab stays inside a dialog, and Escape returns focus to its button", async ({ page }, testInfo) => {
  await openApp(page, { waitForModel: false });
  await page.getByRole("button", { name: /Start a project|All projects/ }).first().click();
  const opener = page.getByRole("button", { name: "New project" }).first();
  await opener.focus();
  await page.keyboard.press("Enter");

  const dialog = page.getByRole("dialog", { name: "New project" });
  await expect(dialog).toBeVisible();
  // The name field asked for focus first; the dialog leaves it there.
  await expect(page.getByLabel("Name")).toBeFocused();

  const inside = () => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'));
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Tab");
    expect(await inside(), `focus left the dialog after ${i + 1} Tab presses`).toBe(true);
  }
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press("Shift+Tab");
    expect(await inside(), `focus left the dialog after ${i + 1} Shift+Tab presses`).toBe(true);
  }
  await shot(page, testInfo, "dialog-focus-inside");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();

  // Closing with the mouse returns focus too.
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();
});

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

test("Enter on Cancel in a confirm cancels, and Escape cancels too", async ({ page, request }, testInfo) => {
  const title = `Keyboard note ${Date.now()}`;
  const made = await request.post(`${backend}/api/notes`, { headers, data: { title, body: "keep me" } });
  expect(made.ok()).toBe(true);
  await openApp(page, { waitForModel: false });
  await page.getByRole("button", { name: "Notes", exact: true }).first().click();
  const row = page.getByText(title);
  await expect(row).toBeVisible({ timeout: 15_000 });

  const ask = async () => {
    await page.getByRole("button", { name: "Delete note" }).first().click();
    const confirm = page.getByRole("alertdialog", { name: `Delete "${title}"?` });
    await expect(confirm).toBeVisible();
    // The destructive button starts focused, so Enter right away still deletes on purpose.
    await expect(confirm.getByRole("button", { name: "Delete" })).toBeFocused();
    return confirm;
  };

  // Shift+Tab to Cancel, then Enter: the note stays.
  let confirm = await ask();
  await page.keyboard.press("Shift+Tab");
  await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
  await shot(page, testInfo, "confirm-cancel-focused");
  await page.keyboard.press("Enter");
  await expect(confirm).toHaveCount(0);
  await expect(row).toBeVisible();

  // Escape backs out as well.
  confirm = await ask();
  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(row).toBeVisible();

  // Enter on the focused Delete does delete.
  confirm = await ask();
  await page.keyboard.press("Enter");
  await expect(confirm).toHaveCount(0);
  await expect(row).toHaveCount(0);
});

// Nothing in the app opens a confirm over a Dialog today, so this mounts the
// real Dialog and useConfirm (served by Vite) in the page and stacks them.
test("Escape on a confirm over a dialog closes only the confirm", async ({ page }) => {
  await openApp(page, { waitForModel: false });
  const result = await page.evaluate(async () => {
    const src = await (await fetch("/src/components/page/Page.tsx")).text();
    const reactUrl = src.match(/from\s+"(\/node_modules\/\.vite\/deps\/react\.js[^"]*)"/)?.[1];
    const domUrl = reactUrl?.replace("/react.js", "/react-dom_client.js");
    if (!reactUrl || !domUrl) return "no react import found in Page.tsx";
    const React = (await import(/* @vite-ignore */ reactUrl)).default;
    const dom = await import(/* @vite-ignore */ domUrl);
    const createRoot = dom.createRoot ?? dom.default.createRoot;
    const { Dialog, useConfirm } = await import(/* @vite-ignore */ "/src/components/page/Page.tsx");
    const h = React.createElement;
    const log: string[] = [];
    (window as any).__stackLog = log;
    function Stack() {
      const [open, setOpen] = React.useState(true);
      const [node, confirm] = useConfirm();
      React.useEffect(() => {
        void confirm({ title: "Stacked confirm", confirmLabel: "Go" }).then((v: boolean) => log.push(`confirm:${v}`));
      }, [confirm]);
      return h(React.Fragment, null,
        open && h(Dialog, { title: "Stacked dialog", onClose: () => { log.push("dialog:closed"); setOpen(false); } }, h("p", null, "Under the confirm")),
        node);
    }
    const host = document.createElement("div");
    document.body.appendChild(host);
    createRoot(host).render(h(Stack));
    return "ok";
  });
  expect(result).toBe("ok");
  const confirm = page.getByRole("alertdialog", { name: "Stacked confirm" });
  const dialog = page.getByRole("dialog", { name: "Stacked dialog" });
  await expect(confirm).toBeVisible();
  await expect(dialog).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(dialog).toBeVisible();
  expect(await page.evaluate(() => (window as any).__stackLog)).toEqual(["confirm:false"]);

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__stackLog)).toEqual(["confirm:false", "dialog:closed"]);
});
