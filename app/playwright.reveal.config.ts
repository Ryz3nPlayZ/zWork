// Only the image reveal test, with no backend, so CI can run it on Windows
// too: there Chromium draws WebGL through ANGLE over Direct3D, as WebView2
// does in the app. `npx playwright test --config playwright.reveal.config.ts`
import { defineConfig } from "@playwright/test";
import base from "./playwright.config";

const vite = (Array.isArray(base.webServer) ? base.webServer : [base.webServer])[1];

export default defineConfig({ ...base, testMatch: "image-reveal.e2e.ts", webServer: [vite!] });
