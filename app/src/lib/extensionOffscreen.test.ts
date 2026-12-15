import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { runInNewContext } from "node:vm";
import { expect, test } from "vitest";

const dir = resolve(__dirname, "../../src-tauri/extension");

// Chrome gives offscreen documents chrome.runtime.getURL but no getManifest.
// The extension must still tell zWork its real version, or zWork calls an
// up-to-date copy out of date (what people saw after updating to 0.8.3).
test("the offscreen socket reports the manifest version without getManifest", async () => {
  const manifest = JSON.parse(readFileSync(resolve(dir, "manifest.json"), "utf8"));
  const urls: string[] = [];
  class FakeSocket {
    static OPEN = 1;
    readyState = 0;
    constructor(url: string) {
      urls.push(url);
    }
  }
  const store: Record<string, string> = { "zwork.extKey": "k" };
  const chrome = {
    runtime: {
      getURL: (p: string) => `chrome-extension://id/${p}`,
      connect: () => ({ onMessage: { addListener() {} }, onDisconnect: { addListener() {} }, postMessage() {} }),
      onMessage: { addListener() {} },
    },
  };
  runInNewContext(readFileSync(resolve(dir, "offscreen.js"), "utf8"), {
    chrome,
    WebSocket: FakeSocket,
    localStorage: { getItem: (k: string) => store[k] ?? null, setItem() {} },
    fetch: async (url: string) => {
      expect(url).toBe("chrome-extension://id/manifest.json");
      return { json: async () => manifest };
    },
    window: { addEventListener() {} },
    setTimeout: () => 0,
    setInterval: () => 0,
    console,
  });
  await new Promise((r) => setTimeout(r, 10));
  expect(urls.length).toBeGreaterThan(0);
  expect(new URL(urls[0]).searchParams.get("v")).toBe(manifest.version);
});
