// End-to-end tests: real user flows in the real UI, against the real zWork
// backend and a fake model (e2e/fake-model.mjs). See docs/TESTING.md.
import { defineConfig, devices } from "@playwright/test";

const backendPort = Number(process.env.E2E_BACKEND_PORT || 8799);
const vitePort = Number(process.env.E2E_VITE_PORT || 1499);
const token = process.env.E2E_TOKEN || "e2e";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "**/*.e2e.ts",
  // One backend is shared, so tests run one at a time. The whole suite is ~1 minute.
  workers: 1,
  fullyParallel: false,
  timeout: 45_000,
  expect: { timeout: 10_000 },
  retries: process.env.CI ? 1 : 0,
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI
    ? [["list"], ["html", { open: "never" }], ["github"]]
    : [["list"], ["html", { open: "never" }]],
  use: {
    baseURL: `http://127.0.0.1:${vitePort}`,
    viewport: { width: 1280, height: 800 },
    screenshot: "only-on-failure",
    trace: "retain-on-failure",
    // The UI's motion is part of what we ship, but tests shouldn't wait on it.
    reducedMotion: "reduce",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 800 } } }],
  webServer: [
    {
      command: "node e2e/engine.mjs",
      port: backendPort,
      reuseExistingServer: !process.env.CI,
      timeout: 60_000,
      stdout: "pipe",
      env: { E2E_BACKEND_PORT: String(backendPort), E2E_TOKEN: token },
    },
    {
      command: `npx vite --port ${vitePort} --strictPort`,
      url: `http://127.0.0.1:${vitePort}`,
      reuseExistingServer: !process.env.CI,
      timeout: 60_000,
      env: {
        ZWORK_PORT: String(backendPort),
        ZWORK_VITE_PORT: String(vitePort),
        ZWORK_SIDECAR_TOKEN: token,
      },
    },
  ],
});
