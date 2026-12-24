// Pictures of the current app (app/) with the data gpui-shots.py made up, to lay beside the native app's.
//   python3 scripts/gpui-shots.py OUT --serve            prints port=N
//   node scripts/react-shots.mjs OUT N [WxH] [dark]      needs `npm ci` in app/
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("../../app/", import.meta.url));
const { chromium } = createRequire(app)("@playwright/test");
const [out, port, size = "1180x760", dark] = process.argv.slice(2);
const [width, height] = size.split("x").map(Number);
const vitePort = 20000 + (process.pid % 20000);
const vite = spawn("node_modules/.bin/vite", ["--port", vitePort, "--strictPort"], {
  cwd: app, stdio: "ignore", env: { ...process.env, ZWORK_PORT: port, ZWORK_VITE_PORT: vitePort, ZWORK_SIDECAR_TOKEN: "gpui-shots" },
});
const url = `http://127.0.0.1:${vitePort}`;
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (let i = 0; !(await fetch(url).then((r) => r.ok, () => false)); i++) {
    if (i > 60) throw new Error("vite did not start");
    await new Promise((r) => setTimeout(r, 500));
  }
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: "reduce" });
  await page.addInitScript((d) => localStorage.setItem("zwork.theme", d ? "dark" : "light"), dark);
  await page.goto(url);
  const nav = page.getByRole("navigation", { name: "Main" });
  await nav.waitFor({ timeout: 60000 });
  const shot = async (name) => {
    await page.waitForTimeout(1200);
    await page.screenshot({ path: `${out}/${name}-${size}${dark ? "-dark" : ""}.png` });
    console.log(name);
  };
  const step = async (name, go) => {
    try { await go(); await shot(name); } catch (e) { console.log(name, "FAILED", String(e).split("\n")[0]); }
  };
  for (const name of ["Home", "Inbox", "Notes", "Meetings", "Scheduled", "Crew", "Finance"])
    await step(name.toLowerCase(), () => nav.getByRole("button", { name: new RegExp(`^${name}`) }).first().click({ timeout: 5000 }));
  await step("project", () => page.getByRole("button", { name: /^Spring offsite/ }).first().click({ timeout: 5000 }));
  await page.goto(url);
  for (const [name, title] of [["chat", "Compare the three"], ["attach", "Birthday ideas"], ["group-chat", "Launch week"]])
    await step(name, async () => {
      await page.keyboard.press("Control+k");
      await page.keyboard.type(title);
      await page.waitForTimeout(700);
      await page.keyboard.press("Enter");
    });
  await step("settings-profile", async () => {
    await page.getByTitle(/settings and account$/).click({ timeout: 5000 });
    await page.getByRole("menu", { name: "Account" }).getByRole("menuitem", { name: /^Settings/ }).click({ timeout: 5000 });
  });
  for (const name of ["General", "Appearance", "Models", "Memory", "Connectors", "Skills", "Privacy"])
    await step(`settings-${name.toLowerCase()}`, () => page.getByRole("button", { name: new RegExp(`^${name}`) }).first().click({ timeout: 4000 }));
} finally {
  await browser.close();
  vite.kill();
}
