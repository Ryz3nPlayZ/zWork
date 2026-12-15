// Settings → Computer access and Home when the Chrome extension is older than
// the app. The UI tests mock the bridge status route (a real extension needs
// Chrome); the last test drives the real backend with a fake extension socket.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, openSettings, shot } from "./helpers";

type Bridge = { connected: boolean; outdated: boolean; update: null | "updating" | "manual" | "other_copy" };

async function mockBridge(page: Page, initial: Partial<Bridge> = {}) {
  const state: Bridge = { connected: true, outdated: false, update: null, ...initial };
  await page.route(
    (url) => url.pathname === "/api/browser-bridge/status",
    (route) =>
      route.fulfill({
        json: {
          connected: state.connected,
          outdated: state.connected && state.outdated,
          paired: true,
          version: state.connected ? (state.outdated ? "0.4.0" : "0.8.2") : null,
          app_version: "0.8.2",
          update: state.update,
        },
      }),
  );
  return state;
}

async function openComputerAccess(page: Page) {
  await openSettings(page);
  await page.getByRole("button", { name: /^Computer access/ }).first().click();
  const row = page.locator("section", { has: page.getByRole("heading", { name: "Your browser" }) });
  await expect(row).toBeVisible();
  return row;
}

test("a connected, current extension is one calm line", async ({ page }, testInfo) => {
  await mockBridge(page);
  await openApp(page);
  const row = await openComputerAccess(page);
  await expect(row.getByText("Connected", { exact: true })).toBeVisible();
  await expect(row.getByText("zWork can work in your Chrome, where you're already signed in.")).toBeVisible();
  await expect(row.getByRole("button")).toHaveCount(0);
  await expect(row.getByText("chrome://extensions")).toHaveCount(0);
  await expect(page.getByTestId("extension-update-step")).toHaveCount(0);
  await shot(page, testInfo, "extension-current");
});

for (const dark of [false, true]) {
  test(`an old extension updates itself, with nothing to do (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const bridge = await mockBridge(page, { outdated: true, update: "updating" });
    await openApp(page, { dark });
    await page.setViewportSize({ width: 1040, height: 560 });
    // Home stays quiet while zWork handles it.
    await page.waitForTimeout(500);
    await expect(page.getByTestId("extension-outdated-card")).toHaveCount(0);

    const row = await openComputerAccess(page);
    await expect(row.getByText("Updating", { exact: true })).toBeVisible();
    await expect(row.getByText("zWork is updating its Chrome extension. This takes a few seconds.")).toBeVisible();
    await expect(row.getByRole("button")).toHaveCount(0);
    await shot(page, testInfo, `extension-updating-${dark ? "dark" : "light"}`);

    // The extension restarts: briefly gone, but this is still part of the update, not a reason to connect again.
    Object.assign(bridge, { connected: false });
    await page.waitForTimeout(2_500);
    await expect(row.getByText("Updating", { exact: true })).toBeVisible();
    await expect(row.getByRole("button", { name: "Connect Chrome" })).toHaveCount(0);

    // Back, up to date.
    Object.assign(bridge, { connected: true, outdated: false, update: null });
    await expect(row.getByText("Connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByTestId("extension-update-step")).toHaveCount(0);
  });
}

for (const dark of [false, true]) {
  test(`when the update fails, one plain step (${dark ? "dark" : "light"})`, async ({ page }, testInfo) => {
    const bridge = await mockBridge(page, { outdated: true, update: "manual" });
    await openApp(page, { dark });
    // Short, narrow window: the card and the step must wrap and stay on screen.
    await page.setViewportSize({ width: 1040, height: 520 });

    const card = page.getByTestId("extension-outdated-card");
    await expect(card).toContainText("Your Chrome extension needs an update");
    await expect(card).toContainText("zWork couldn't update it by itself. It takes one step.");
    await expectInsideViewport(page, card, "needs-an-update card");
    await shot(page, testInfo, `extension-manual-home-${dark ? "dark" : "light"}`);
    await card.getByRole("button", { name: "Show me how" }).click();

    const step = page.getByTestId("extension-update-step");
    await expect(step).toContainText("click the reload arrow on zWork");
    await expect(page.getByText("Needs an update", { exact: true })).toBeVisible();
    await step.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, step, "update step");
    await shot(page, testInfo, `extension-manual-${dark ? "dark" : "light"}`);

    // Reloading didn't help: Chrome loads another folder. Say so, and show the right one.
    bridge.update = "other_copy";
    await expect(page.getByText("Chrome loads zWork from a different folder")).toBeVisible({ timeout: 5_000 });
    await expect(step).toContainText("click Remove on zWork");
    await page.route((u) => u.pathname === "/api/extension/folder", (route) => route.fulfill({ json: { extension_dir: "/zwork/chrome-extension" } }));
    const revealed = page.waitForRequest((r) => new URL(r.url()).pathname === "/api/files/open");
    await page.route((u) => u.pathname === "/api/files/open", (route) => route.fulfill({ json: { ok: true, path: "/zwork/chrome-extension", revealed: true } }));
    await step.getByRole("button", { name: "Show the folder" }).click();
    expect((await revealed).postDataJSON()).toEqual({ path: "/zwork/chrome-extension", reveal: true });
    await step.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, step, "other-folder step");
    await shot(page, testInfo, `extension-other-copy-${dark ? "dark" : "light"}`);

    // Fixed by hand: back to one line.
    Object.assign(bridge, { outdated: false, update: null });
    await expect(page.getByText("Connected", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(step).toHaveCount(0);
  });
}

test("no extension: one way to connect (dark)", async ({ page }, testInfo) => {
  await mockBridge(page, { connected: false });
  await openApp(page, { dark: true });
  const row = await openComputerAccess(page);
  await expect(row.getByText("Not connected", { exact: true })).toBeVisible();
  await expect(row.getByRole("button", { name: "Connect Chrome" })).toBeVisible();
  await expect(page.getByTestId("extension-update-step")).toHaveCount(0);
  await expect(page.getByTestId("extension-outdated-card")).toHaveCount(0);
  await shot(page, testInfo, "extension-not-connected-dark");
});

test("a backend that can't answer the extension check logs one error, not one per check", async ({ page }) => {
  const logged: string[] = [];
  page.on("console", (m) => m.text().includes("Failed to check browser bridge") && logged.push(m.text()));
  await page.route((url) => url.pathname === "/api/browser-bridge/status", (route) => route.fulfill({ status: 500, body: "down" }));
  await openApp(page);
  for (let i = 0; i < 3; i++) {
    await page.evaluate(() => window.dispatchEvent(new Event("focus"))); // each focus runs the check again
    await page.waitForTimeout(300);
  }
  await expect(page.getByTestId("extension-outdated-card")).toHaveCount(0);
  expect(logged.length).toBeLessThanOrEqual(1);
});

// The real backend, with a fake extension on the bridge socket.
test("the backend asks an old extension to reload once, and spots a copy it can't update", async ({ request, page }) => {
  const port = Number(process.env.E2E_BACKEND_PORT || 8799);
  const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
  const base = `http://127.0.0.1:${port}`;
  const { code } = await (await request.get(`${base}/api/extension/pair-code`, { headers })).json();
  const { key } = await (await request.post(`${base}/api/extension/pair`, { data: { code } })).json();
  const status = async () => (await (await request.get(`${base}/api/browser-bridge/status`, { headers })).json()) as Record<string, unknown>;
  const appVersion = (await status()).app_version as string;

  /** Connects as extension `v`; `reload` decides how it answers a reload. Records the actions it gets.
   *  Runs in the test browser: CI's Node 20 has no WebSocket. */
  const connect = async (v: string, reload: "ok" | "error") => {
    const url = `ws://127.0.0.1:${port}/ws?key=${key}&v=${v}`;
    const i = await page.evaluate(
      async ([url, reload]) => {
        const w = window as unknown as { exts?: { ws: WebSocket; got: string[] }[] };
        const ws = new WebSocket(url);
        const got: string[] = [];
        ws.onmessage = (e) => {
          const msg = JSON.parse(String(e.data));
          got.push(msg.action);
          ws.send(JSON.stringify(reload === "ok" ? { id: msg.id, ok: true, result: { reloading: true } } : { id: msg.id, ok: false, error: "Unknown action: reload" }));
        };
        await new Promise((res, rej) => ((ws.onopen = res), (ws.onerror = rej)));
        w.exts = [...(w.exts ?? []), { ws, got }];
        return w.exts.length - 1;
      },
      [url, reload] as const,
    );
    type W = { exts: { ws: WebSocket; got: string[] }[] };
    return {
      got: () => page.evaluate((i) => (window as unknown as W).exts[i].got, i),
      close: () =>
        page.evaluate(
          (i) =>
            new Promise((res) => {
              const { ws } = (window as unknown as W).exts[i];
              ws.onclose = res;
              ws.close();
            }),
          i,
        ),
    };
  };

  // An old copy that knows the reload command: told to reload, the page says "updating".
  let ext = await connect("0.4.1", "ok");
  await expect.poll(() => ext.got()).toEqual(["reload"]);
  expect((await status()).update).toBe("updating");
  await ext.close();
  // It comes back current: nothing more to do.
  ext = await connect(appVersion, "ok");
  await expect.poll(async () => (await status()).outdated).toBe(false);
  expect((await status()).update).toBeNull();
  await new Promise((r) => setTimeout(r, 500));
  expect(await ext.got()).toEqual([]);
  await ext.close();

  // A copy too old to know the command: one step by hand.
  ext = await connect("0.4.2", "error");
  await expect.poll(async () => (await status()).update).toBe("manual");
  await ext.close();
  // Back at the same old version after that: Chrome loads another folder. Not asked again.
  ext = await connect("0.4.2", "ok");
  await expect.poll(async () => (await status()).update).toBe("other_copy");
  await new Promise((r) => setTimeout(r, 500));
  expect(await ext.got()).toEqual([]);
  await ext.close();
  await expect.poll(async () => (await status()).connected).toBe(false);
});
