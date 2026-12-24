// Exports the crew faces of the current app (the `bot-avatars` package, MIT) for
// the native app's `crew_face.rs`: a column per kind, a row per crew colour.
//   node scripts/crew-faces.mjs crates/zwork-app/assets/crew-faces.png
import { createRequire } from "node:module";
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
const app = fileURLToPath(new URL("../../app/", import.meta.url));
const need = createRequire(app);
const { chromium } = need("playwright");
const { build } = createRequire(need.resolve("vite"))("esbuild");

const [out] = process.argv.slice(2);
// CREW_COLORS in CrewEditor.tsx.
const COLORS = ["#d97757", "#52796f", "#6d597a", "#3a6ea5", "#b5651d", "#a44a3f", "#2a9d8f", "#c9a227"];
const entry = `import React from "react"; import { createRoot } from "react-dom/client"; import * as b from "bot-avatars";
window.types = b.botAvatarTypes;
window.draw = (colors, theme) => { document.body.innerHTML = "<div id=r></div>"; createRoot(document.getElementById("r")).render(
  colors.flatMap((color) => b.botAvatarTypes.map((type) => React.createElement(b.BotAvatar, { key: color + type, type, color, size: 48, state: "default", interactive: false, shading: "smooth", theme })))); };`;
const js = (await build({ stdin: { contents: entry, resolveDir: app }, bundle: true, write: false, define: { "process.env.NODE_ENV": '"production"' } })).outputFiles[0].text;
const browser = await chromium.launch();
const page = await browser.newPage({ deviceScaleFactor: 2, reducedMotion: "reduce" });
await page.setContent("<body></body>");
await page.addScriptTag({ content: js });
const sheet = async (theme) => {
  await page.evaluate(([c, t]) => window.draw(c, t), [COLORS, theme]);
  await page.waitForTimeout(1500);
  return page.evaluate((rows) => {
    const all = [...document.querySelectorAll("canvas")], n = window.types.length, w = all[0].width;
    const s = Object.assign(document.createElement("canvas"), { width: w * n, height: w * rows }), g = s.getContext("2d");
    all.forEach((c, i) => g.drawImage(c, (i % n) * w, Math.floor(i / n) * w));
    return { types: window.types, w, url: s.toDataURL() };
  }, COLORS.length);
};
const light = await sheet("light"), dark = await sheet("dark");
await browser.close();
writeFileSync(out, Buffer.from(light.url.split(",")[1], "base64"));
console.log(`${light.types.join(" ")}\n${light.w} px each; dark theme ${dark.url === light.url ? "is the same" : "DIFFERS"}`);
