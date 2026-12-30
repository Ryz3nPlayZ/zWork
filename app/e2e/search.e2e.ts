// Quick search (Ctrl+K): find a chat by its name or by what was said in it, or go
// to a page. People type at once, so no letter may get lost while it opens.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

type Said = { role: string; content: string };

async function serve(page: Page) {
  const long = "Thanks for the notes. We went through every supplier, and in the end:\n\n| Hall | Price |\n| --- | --- |\n";
  const chats: Record<string, { title: string; messages: Said[] }> = {
    birthday: { title: "Birthday ideas for Sam", messages: [{ role: "user", content: "Ideas for a dinner?" }, { role: "assistant", content: "A picnic by the lake." }] },
    venue: { title: "Offsite", messages: [{ role: "user", content: "Which hall?" }, { role: "assistant", content: `${long}| **Harbour Hall** | the cheapest one |` }, { role: "user", content: "Thanks" }] },
    settings: { title: "Settings for the new printer", messages: [{ role: "user", content: "How do I set it up?" }] },
  };
  const row = (id: string, i: number) => ({
    id, title: chats[id].title, created_at: 1, updated_at: Date.now() - i * 60_000, message_count: chats[id].messages.length, model: "e2e",
    preview: chats[id].messages.at(-1)!.content,
  });
  await page.route("**/api/chats", (r) => (r.request().method() === "GET" ? r.fulfill({ json: { chats: Object.keys(chats).map(row) } }) : r.fallback()));
  // The real answer of the engine is tested there (chatstore::search); this one finds the hall.
  await page.route("**/api/chats/search?**", (r) => {
    const q = new URL(r.request().url()).searchParams.get("q")!.toLowerCase();
    return r.fulfill({ json: { chats: "harbour hall".startsWith(q) ? [{ id: "venue", excerpt: chats.venue.messages[1].content }] : [] } });
  });
  for (const id of Object.keys(chats)) {
    await page.route(`**/api/chats/${id}?**`, (r) => r.fulfill({ json: { ...row(id, 0), messages: chats[id].messages.map((m, i) => ({ id: `${id}${i}`, created_at: 1, ...m })) } }));
    await page.route(`**/api/chats/${id}`, (r) => r.fulfill({ json: { ...row(id, 0), messages: chats[id].messages.map((m, i) => ({ id: `${id}${i}`, created_at: 1, ...m })) } }));
  }
}

test("while the chats load, the sidebar doesn't say there are none", async ({ page }) => {
  await serve(page);
  let answer = () => {};
  const held = new Promise<void>((done) => (answer = done));
  await page.route("**/api/chats", async (r) => {
    await held;
    await r.fallback();
  });
  await openApp(page, { waitForModel: false });
  await expect(page.getByText("No chats yet")).toHaveCount(0);
  answer();
  await expect(page.getByText("Birthday ideas for Sam").first()).toBeVisible();
});

test("typing at once finds the chat, by its name or by what was said in it", async ({ page }) => {
  await serve(page);
  await openApp(page, { waitForModel: false });
  await expect(page.getByText("Birthday ideas for Sam").first()).toBeVisible();

  // No pause between the shortcut and the words, and not in the order of the title.
  await page.keyboard.press("Control+k");
  await page.keyboard.type("sam birthday");
  const search = page.getByRole("dialog", { name: "Search" });
  await expect(search.getByRole("combobox")).toHaveValue("sam birthday");
  await page.keyboard.press("Enter");
  await expect(search).toHaveCount(0);
  await expect(page.getByText("A picnic by the lake.")).toBeVisible();

  // Said in the middle of another chat: the words around it show, not the start of the message.
  await page.keyboard.press("Control+k");
  await page.keyboard.type("harbour");
  const hit = search.getByRole("option", { name: /Offsite/ });
  await expect(hit).toContainText("Price Harbour Hall the cheapest one");
  await expect(hit).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Which hall?")).toBeVisible();
});

for (const dark of [false, true]) {
  test(`pages, arrows and the empty list (${dark ? "dark, short" : "light"})`, async ({ page }, testInfo) => {
    if (dark) await page.setViewportSize({ width: 860, height: 480 });
    await serve(page);
    await openApp(page, { dark, waitForModel: false });
    await expect(page.getByText("Birthday ideas for Sam").first()).toBeVisible();
    await page.keyboard.press("Control+k");
    const search = page.getByRole("dialog", { name: "Search" });
    await expect(search.getByText("Recent chats")).toBeVisible();
    await expectInsideViewport(page, search, "the search window");
    await page.waitForTimeout(400);
    await shot(page, testInfo, `search-open-${dark ? "dark" : "light"}`);
    const { violations } = await new AxeBuilder({ page }).include("[role=dialog]").withTags(["wcag2a", "wcag2aa"]).analyze();
    expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" | ")}`)).toEqual([]);

    // The page itself comes before a chat that happens to have the word.
    await page.keyboard.type("sett");
    await expect(search.getByRole("option").first()).toHaveText(/^Settings/);
    await expect(search.getByRole("option", { name: /new printer/ })).toBeVisible();
    await shot(page, testInfo, `search-typed-${dark ? "dark" : "light"}`);

    await search.getByRole("combobox").fill("zebra crossing");
    await expect(search.getByText("Nothing found for")).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(search).toBeVisible();

    await search.getByRole("combobox").fill("");
    for (let i = 0; i < 30; i++) await page.keyboard.press("ArrowDown");
    const last = search.getByRole("option").last();
    await expect(last).toHaveAttribute("aria-selected", "true");
    await expect(last).toBeInViewport();
    await search.getByRole("combobox").fill("meetings");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "Meetings", exact: true })).toBeVisible();

    await page.keyboard.press("Control+k");
    await page.keyboard.press("Escape");
    await expect(search).toHaveCount(0);
  });
}
