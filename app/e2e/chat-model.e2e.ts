// Every chat goes on with the model last used in it. Before, one pick counted for
// the whole app and was forgotten on restart, so a chat on your own model quietly
// continued on another one, and on another bill.
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { composer, openApp, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

/** The model the message box shows; also what the next message goes to. */
const picker = (page: Page, name: string) => page.locator("main").getByRole("button", { name: new RegExp(`^${name}`) }).last();

async function pick(page: Page, from: string, to: string) {
  await picker(page, from).click();
  await page.getByRole("button", { name: /^Your models/ }).click();
  await page.getByRole("option", { name: new RegExp(to) }).click();
  await expect(picker(page, to)).toBeVisible();
}

test("each chat keeps its model, also after a restart; new chats don't take it over", async ({ page, request }, testInfo) => {
  test.setTimeout(120_000);
  const settings = await (await request.get(`${backend}/api/settings`, { headers })).json();
  const base = settings.custom_models.find((m: { id: string }) => m.id === "e2e").base_url_override;
  const made = await request.post(`${backend}/api/custom-models`, {
    headers,
    data: { name: "Second model", shape: "openai", credential: "ollama", model_id: "e2e-second-model", base_url_override: base },
  });
  const second: string = (await made.json()).id;
  const chats = async (): Promise<{ id: string; title: string; model: string }[]> =>
    (await (await request.get(`${backend}/api/chats`, { headers })).json()).chats;
  const modelOf = async (title: string) => (await chats()).find((c) => c.title === title)?.model;
  /** The test model gives every chat the same title; this names the newest one. */
  const name = async (title: string) => {
    const res = await request.patch(`${backend}/api/chats/${(await chats())[0].id}`, { headers, data: { title } });
    expect(res.ok()).toBe(true);
  };
  /** Opens the chat and waits until the start screen has faded out. */
  const openApples = async () => {
    await page.getByRole("button", { name: /Apples/ }).first().click();
    await expect(page.getByText("More about apples")).toBeVisible();
    await waitForTurnEnd(page);
  };

  try {
    await openApp(page);
    await send(page, "Chat about apples");
    await waitForTurnEnd(page);
    await expect.poll(async () => (await chats())[0]?.title).toMatch(/^Hello/);
    await name("Apples");
    const apples = (await chats())[0].id;
    // The chat started on one model and goes on with another.
    await pick(page, "E2E model", "Second model");
    await send(page, "More about apples");
    await waitForTurnEnd(page);
    await expect.poll(() => modelOf("Apples")).toBe(second);

    // Restart: a new chat is on the default model, the old one on its own.
    await page.reload();
    await expect(picker(page, "E2E model")).toBeVisible({ timeout: 30_000 });
    await openApples();
    await expect(picker(page, "Second model")).toBeVisible();
    await shot(page, testInfo, "chat-keeps-its-model");
    await send(page, "And now pears");
    await waitForTurnEnd(page);
    await expect.poll(() => modelOf("Apples")).toBe(second);

    // Answered from somewhere else meanwhile, on another model (the Chrome panel): that one counts now.
    await page.reload();
    await expect(page.getByRole("button", { name: /Apples/ }).first()).toBeVisible();
    const reply = (model: string) =>
      request.post(`${backend}/api/chat/stream`, { headers, data: { chat_id: apples, message: "hello", model } }).then((res) => res.text());
    await reply("e2e");
    await openApples();
    await expect(picker(page, "E2E model")).toBeVisible();
    await reply(second);
    await page.reload();
    await openApples();
    await expect(picker(page, "Second model")).toBeVisible();

    await page.getByRole("button", { name: /^New chat/ }).first().click();
    await expect(composer(page)).toBeVisible();
    await expect(picker(page, "E2E model")).toBeVisible();
    await send(page, "Chat about bridges");
    await waitForTurnEnd(page);
    expect((await chats())[0].model).toBe("e2e");
    await openApples();
    await expect(picker(page, "Second model")).toBeVisible();

    // Its model is gone: the chat still works, on the one new chats use.
    await request.delete(`${backend}/api/custom-models/${second}`, { headers });
    await page.reload();
    await openApples();
    await expect(picker(page, "E2E model")).toBeVisible({ timeout: 30_000 });
    await send(page, "One more thing");
    await waitForTurnEnd(page);
    await expect.poll(() => modelOf("Apples")).toBe("e2e");
  } finally {
    await request.delete(`${backend}/api/custom-models/${second}`, { headers });
  }
});
