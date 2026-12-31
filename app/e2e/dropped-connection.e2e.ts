// The line between the window and the engine can drop: the laptop sleeps, the
// webview gives up on a request. The engine keeps working. The app then sent
// the same message again: a second reply, billed again, and for a first
// message a second chat.
import { expect, test } from "./test";
import { composer, openApp, send, shot, waitForTurnEnd } from "./helpers";
import type { Page } from "@playwright/test";

const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

/**
 * Breaks the next chat request after the engine has it. `after`: the text to let
 * through first ("" for none); `forMs`: how long the line then stays silent
 * before it breaks, as after a sleep.
 */
async function breakNextReply(page: Page, after: string, forMs: number) {
  await page.evaluate(
    ({ after, forMs }) => {
      const real = window.fetch;
      window.fetch = async (input, init) => {
        const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
        if (!url.includes("/api/chat/stream")) return real(input, init);
        window.fetch = real;
        const resp = await real(input, init);
        const wait = () => new Promise((r) => setTimeout(r, forMs));
        if (!after) {
          await wait();
          await resp.body?.cancel();
          throw new TypeError("Load failed");
        }
        const reader = resp.body!.getReader();
        let seen = "";
        const body = new ReadableStream<Uint8Array>({
          async pull(c) {
            const { value } = await reader.read();
            seen += new TextDecoder().decode(value);
            if (value) c.enqueue(value);
            if (!seen.includes(after)) return;
            await reader.cancel();
            await wait();
            c.error(new TypeError("Load failed"));
          },
        });
        return new Response(body, { status: resp.status, headers: resp.headers });
      };
    },
    { after, forMs },
  );
}

type Row = { role: string; content: unknown };
/** Every saved chat that has `text` in one of the person's messages. */
async function chatsWith(page: Page, text: string): Promise<Row[][]> {
  const { chats } = await (await page.request.get("/api/chats", { headers })).json();
  const all: Row[][] = await Promise.all(
    chats.map(async (c: { id: string }) => (await (await page.request.get(`/api/chats/${c.id}`, { headers })).json()).messages),
  );
  return all.filter((rows) => rows.some((m) => m.role === "user" && JSON.stringify(m.content).includes(text)));
}

/** The message is there once, with one answer. */
async function expectAskedOnce(page: Page, text: string, replies = 1) {
  const found = await chatsWith(page, text);
  expect(found.length, "chats with this message").toBe(1);
  const at = found[0].findIndex((m) => m.role === "user" && JSON.stringify(m.content).includes(text));
  expect(found[0].slice(at).map((m) => m.role), "from this message on").toEqual(["user", "assistant"]);
  // And on screen: that many replies, finished, with their buttons.
  await expect(page.locator("main").getByRole("button", { name: "Regenerate" })).toHaveCount(replies);
}

test("a first message whose line drops makes one chat, with its answer", async ({ page }, testInfo) => {
  await openApp(page);
  await breakNextReply(page, "", 300);
  await send(page, "First words 4711");
  await expect(page.getByText("Hello from the test model. Everything is working.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expectAskedOnce(page, "First words 4711");
  await shot(page, testInfo, "first-message");
});

test("a reply that is still going when the line comes back carries on, with nothing twice", async ({ page }) => {
  await openApp(page);
  await breakNextReply(page, "part3.", 1500);
  await send(page, "[e2e:slow] Count for Cyd.");
  await expect(page.getByText("part20.")).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText("part40.")).toBeVisible({ timeout: 15_000 });
  await waitForTurnEnd(page);
  await expectAskedOnce(page, "[e2e:slow] Count for Cyd.");
  const shown = await page.getByText("part40.").innerText();
  expect(shown.match(/part\d+\./g)).toEqual(Array.from({ length: 40 }, (_, i) => `part${i + 1}.`));
});

for (const dark of [false, true]) {
  test(`a reply that finishes while the line is down shows in full (${dark ? "dark, short" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 560 });
    await openApp(page, { dark });
    const text = `[e2e:slow] Count for ${dark ? "Ben" : "Ada"}.`;
    await breakNextReply(page, "part3.", 9000);
    await send(page, text);
    await expect(page.getByText("part3.")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText("part40.")).toBeVisible({ timeout: 30_000 });
    await waitForTurnEnd(page);
    await expectAskedOnce(page, text);
    const shown = await page.getByText("part40.").innerText();
    expect(shown.match(/part\d+\./g)).toEqual(Array.from({ length: 40 }, (_, i) => `part${i + 1}.`));
    await shot(page, testInfo, `finished-away-${dark ? "dark" : "light"}`);
    // The chat goes on as usual.
    await composer(page).fill("hello");
    await composer(page).press("Enter");
    await expect(page.getByText("Hello from the test model. Everything is working.")).toBeVisible({ timeout: 30_000 });
  });
}

test("a later message whose line drops is answered once", async ({ page }) => {
  await openApp(page);
  await send(page, "hello");
  await expect(page.getByText("Hello from the test model. Everything is working.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await breakNextReply(page, "", 2500);
  await send(page, "Second words 4712");
  await expect(page.getByText("Hello from the test model. Everything is working.")).toHaveCount(2, { timeout: 30_000 });
  await waitForTurnEnd(page);
  await page.waitForTimeout(500);
  await expectAskedOnce(page, "Second words 4712", 2);
});

test("a message that never reached the engine is sent again, once", async ({ page }) => {
  await openApp(page);
  await send(page, "hello");
  await expect(page.getByText("Hello from the test model. Everything is working.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  let refused = 0;
  await page.route("**/api/chat/stream", (route) => (refused++ < 2 ? route.abort("connectionrefused") : route.continue()));
  await send(page, "Third words 4713");
  await expect(page.getByText("Hello from the test model. Everything is working.")).toHaveCount(2, { timeout: 30_000 });
  await waitForTurnEnd(page);
  await expectAskedOnce(page, "Third words 4713", 2);
});

test("a message the engine turns down says so and isn't sent over and over", async ({ page }) => {
  await openApp(page);
  let asked = 0;
  await page.route("**/api/chat/stream", (route) => {
    asked++;
    return route.fulfill({ status: 500, body: "no" });
  });
  await send(page, "Fourth words 4714");
  await expect(page.getByText("zWork couldn't start this reply. Try again in a moment.")).toBeVisible({ timeout: 15_000 });
  await page.waitForTimeout(3000);
  expect(asked).toBe(1);
});
