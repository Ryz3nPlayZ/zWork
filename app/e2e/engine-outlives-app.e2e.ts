// When the app is force-quit or crashes, its engine goes on for a while:
// a reply or a scheduled job is still working. Nobody reads the engine's log
// any more then, and writing one line to it killed the work without a word.
import { spawn } from "node:child_process";
import { expect, test } from "@playwright/test";

const port = Number(process.env.E2E_BACKEND_PORT || 8799) + 5;
const url = `http://127.0.0.1:${port}/api`;
const headers = { "x-zwork-token": "outlives", "content-type": "application/json" };

test("a reply goes on when nobody reads the engine's log any more", async () => {
  const engine = spawn(process.execPath, ["e2e/engine.mjs"], {
    env: { ...process.env, E2E_BACKEND_PORT: String(port), E2E_CLOUD_PORT: String(port + 1), E2E_TOKEN: "outlives" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  try {
    engine.stdout.resume();
    engine.stderr.resume();
    await expect.poll(() => fetch(`${url}/health`, { headers }).then((r) => r.ok, () => false), { timeout: 30_000 }).toBe(true);
    engine.stdout.destroy();
    engine.stderr.destroy();
    // A failing model is one thing the engine always writes down.
    const reply = await fetch(`${url}/chat/stream`, {
      method: "POST",
      headers,
      body: JSON.stringify({ message: "[e2e:bad-request] Summarise this.", model: "e2e" }),
    });
    const events = await reply.text();
    expect(events).toContain("couldn't handle this message");
    expect(events).toContain('"type":"end"');
  } finally {
    engine.kill();
  }
});
