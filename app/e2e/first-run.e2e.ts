// The desktop app from a person's first start: sign in, the welcome screen, the
// first message, and starts without our server. A stand-in plays the desktop
// window. The engine is a fresh one of its own, since signing in changes its
// settings; the address the app uses (8787, the real app's) leads to it.
import { spawn, type ChildProcess } from "node:child_process";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, send, shot, waitForTurnEnd } from "./helpers";

const port = Number(process.env.E2E_BACKEND_PORT || 8799) + 10;
const backend = `http://127.0.0.1:${port}`;
const token = process.env.E2E_TOKEN || "e2e";
let engine: ChildProcess;
let modelUrl = "";

test.describe.configure({ mode: "serial" });
test.beforeAll(async () => {
  engine = spawn(process.execPath, [fileURLToPath(new URL("engine.mjs", import.meta.url))], {
    env: { ...process.env, E2E_BACKEND_PORT: String(port), E2E_CLOUD_PORT: String(port + 2), E2E_FRESH: "1" },
    stdio: ["ignore", "pipe", "ignore"],
  });
  modelUrl = await new Promise<string>((resolve, reject) => {
    engine.stdout!.on("data", (d) => {
      const url = /fake model at (\S+),/.exec(String(d))?.[1];
      if (url) resolve(url);
    });
    engine.on("exit", (code) => reject(new Error(`the engine stopped (${code})`)));
  });
});
test.afterAll(() => void engine?.kill());
const cors = { "access-control-allow-origin": "*", "access-control-allow-headers": "*", "access-control-allow-methods": "*" };
const ada = {
  user_id: "ada", email: "ada@example.com", name: "Ada Park", tier: "free",
  created_at: "2026-01-01T00:00:00Z", updated_at: "2026-01-01T00:00:00Z",
};

/** What our server answers: signed in, session ended, broken, or no answer at all. */
type Server = "up" | "ended" | "broken" | "unreachable";

async function desktop(page: Page, { dark = false } = {}) {
  const state = { server: "up" as Server, googleSignIn: "ok" as "ok" | "closed" | "access_denied" };
  await page.exposeFunction("googleSignIn", () => state.googleSignIn);
  await page.addInitScript(([sidecar, theme]) => {
    if (!sessionStorage.getItem("e2e-init")) {
      sessionStorage.setItem("e2e-init", "1");
      localStorage.clear();
      localStorage.setItem("zwork.theme", theme);
      localStorage.setItem("zwork:start-view", "chat");
    }
    const label = "main";
    let id = 0;
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label }, currentWebview: { label, windowLabel: label } },
        transformCallback: () => ++id,
        unregisterCallback: () => {},
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string) => {
          if (cmd === "get_sidecar_token") return sidecar;
          if (cmd === "plugin:app|version") return "0.8.7";
          if (cmd === "plugin:event|listen") return ++id;
          if (cmd === "begin_desktop_auth") {
            const answer = await (window as any).googleSignIn();
            if (answer === "ok") return "code-from-google";
            // Like the real window, a closed page never answers.
            if (answer === "closed") return new Promise(() => {});
            throw answer;
          }
          return null;
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
    });
  }, [token, dark ? "dark" : "light"]);
  await page.route("http://127.0.0.1:8787/**", async (route) => {
    if (route.request().method() === "OPTIONS") return route.fulfill({ status: 204, headers: cors });
    const url = route.request().url().replace("http://127.0.0.1:8787", backend);
    const { origin: _, "content-length": __, ...headers } = route.request().headers();
    // Signing in points the engine at our server; here that is the fake model.
    const postData = route.request().postData()?.replaceAll("https://api.tryzwork.app/api", modelUrl);
    const response = await route.fetch({ url, headers, postData }).catch(() => null);
    await (response ? route.fulfill({ response, headers: { ...response.headers(), ...cors } }) : route.abort()).catch(() => {});
  });
  await page.route("https://api.tryzwork.app/**", (route) => {
    if (route.request().method() === "OPTIONS") return route.fulfill({ status: 204, headers: cors });
    if (state.server === "unreachable") return route.abort("internetdisconnected");
    if (state.server === "broken") return route.fulfill({ status: 503, headers: cors, body: "down" });
    if (state.server === "ended") return route.fulfill({ status: 401, headers: cors, body: "not_signed_in" });
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/desktop/auth/exchange") return route.fulfill({ headers: cors, json: { token: "ada-token", user: ada } });
    if (path === "/api/session") return route.fulfill({ headers: cors, json: ada });
    return route.fulfill({ status: 404, headers: cors, body: "" });
  });
  return state;
}

async function readable(page: Page) {
  // Wait for the fades, or half-faded text counts as too faint.
  await page.waitForTimeout(1200);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" | ")}`)).toEqual([]);
}

const signIn = (page: Page) => page.getByRole("button", { name: "Continue with Google" });

test("a first start: sign in, choose a first job, get a first reply", async ({ page, request }, testInfo) => {
  const state = await desktop(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Sign in to continue" })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("link", { name: "Privacy Policy" })).toHaveAttribute("href", "https://tryzwork.app/privacy");
  await readable(page);
  await shot(page, testInfo, "first-run-sign-in");

  // Google said no: say so, and let the person try again.
  state.googleSignIn = "access_denied";
  await signIn(page).click();
  await expect(page.getByText("Sign in failed. Please try again.")).toBeVisible();
  // Google's page was closed: nothing ever comes back, so don't make them wait.
  state.googleSignIn = "closed";
  await signIn(page).click();
  await expect(page.getByRole("button", { name: "Waiting for your browser…" })).toBeDisabled();
  await readable(page);
  await shot(page, testInfo, "first-run-waiting");
  state.googleSignIn = "ok";
  await page.getByRole("button", { name: "Try again" }).click();

  await expect(page.getByRole("heading", { name: "Welcome, Ada." })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Morning inbox summary" }).click();
  await readable(page);
  await shot(page, testInfo, "first-run-welcome");
  await page.getByRole("button", { name: "Start" }).click();

  await expect(composer(page)).toHaveValue(/^Summarize my inbox each morning/, { timeout: 30_000 });
  // The name zWork uses from now on, also with the AI.
  const me = await request.get(`${backend}/api/me`, { headers: { "x-zwork-token": token } });
  expect((await me.json()).name).toBe("Ada");
  await expect(page.getByTitle("zWork", { exact: true }).first()).toBeVisible();
  await shot(page, testInfo, "first-run-start");
  await send(page, "hello");
  await expect(page.getByText(/Everything is working/).last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
});

test("without our server zWork still opens, with your chats", async ({ page }, testInfo) => {
  const state = await desktop(page);
  await page.goto("/");
  await signIn(page).click();
  await expect(composer(page)).toBeVisible({ timeout: 30_000 });
  for (const server of ["unreachable", "broken"] as const) {
    state.server = server;
    await page.reload();
    await expect(composer(page)).toBeVisible({ timeout: 30_000 });
    await expect(page.getByRole("button", { name: "hello" }).first()).toBeVisible();
    await expect(signIn(page)).toHaveCount(0);
    await shot(page, testInfo, `without-server-${server}`);
  }
  // A session that really ended does ask to sign in again.
  state.server = "ended";
  await page.reload();
  await expect(signIn(page)).toBeVisible({ timeout: 30_000 });
});
