// A chat with many messages: opens with the newest, earlier ones join while
// scrolling up, and what you're reading stays where it is.
import { openApp, removeCrew, shot } from "./helpers";
import { expect, test } from "./test";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

test("a long chat opens with the newest messages and shows the rest on the way up", async ({ page, request }, testInfo) => {
  const { id } = await (await request.post(`${backend}/api/chats`, { headers, data: { title: "Lease, all year", model: "e2e" } })).json();
  for (let i = 1; i <= 40; i++) {
    const sent = await request.post(`${backend}/api/chat/stream`, { headers, data: { chat_id: id, message: `Question ${i}.`, model: "e2e" } });
    expect(sent.ok()).toBeTruthy();
  }
  await openApp(page);
  await page.getByText("Lease, all year").first().click();
  const question = (n: number) => page.getByText(`Question ${n}.`, { exact: true });
  await expect(question(40)).toBeInViewport();
  await expect(question(1)).toHaveCount(0);
  const drawn = () => page.getByText(/^Question \d+\.$/).count();
  expect(await drawn()).toBeLessThan(40);

  // Go up to where earlier messages are about to join, and watch one message.
  const placeIsKept = async () => {
    const start = await drawn();
    const firstDrawn = question(41 - start);
    const y = await firstDrawn.evaluate((el) => {
      let box = el.parentElement!;
      while (getComputedStyle(box).overflowY !== "auto") box = box.parentElement!;
      box.scrollTop = 120;
      return el.getBoundingClientRect().top;
    });
    await expect.poll(drawn).toBeGreaterThan(start);
    await page.waitForTimeout(300);
    expect(Math.abs((await firstDrawn.evaluate((el) => el.getBoundingClientRect().top)) - y)).toBeLessThan(2);
  };
  await placeIsKept();
  // Safari, and so the Mac app, gives no help with that.
  await page.addStyleTag({ content: "* { overflow-anchor: none !important }" });
  await placeIsKept();

  // All the way up.
  await page.mouse.move(700, 400);
  await expect(async () => {
    await page.mouse.wheel(0, -3000);
    await expect(question(1)).toBeInViewport({ timeout: 200 });
  }).toPass({ timeout: 15_000 });
  expect(await drawn()).toBe(40);
  await expect(page.getByRole("button", { name: "Show earlier messages" })).toHaveCount(0);
  await shot(page, testInfo, "long-chat-top");

  // Writing brings you back to the end.
  await page.getByPlaceholder(/message|reply/i).last().fill("hello");
  await page.keyboard.press("Enter");
  await expect(page.getByText("hello", { exact: true })).toBeInViewport();
});

test("a long group chat opens with the newest messages too", async ({ page, request }, testInfo) => {
  test.setTimeout(120_000);
  const NAME = "Maxine Ops";
  await removeCrew(request, [NAME]);
  const member = await (await request.post(`${backend}/api/crew`, { headers, data: { name: NAME, instructions: "Maxine helps with ops." } })).json();
  try {
    const { id } = await (await request.post(`${backend}/api/chats`, { headers, data: { title: "Long group", model: "e2e", crew_ids: [member.id] } })).json();
    for (let i = 1; i <= 40; i++) {
      const sent = await request.post(`${backend}/api/chats/${id}/group/send`, { headers, data: { message: `Question ${i}.`, model: "e2e" } });
      expect(sent.ok()).toBeTruthy();
    }
    await expect
      .poll(async () => (await (await request.get(`${backend}/api/chats/${id}`, { headers })).json()).group_busy, { timeout: 60_000 })
      .toBe(false);
    await openApp(page);
    await page.getByText("Long group").first().click();
    const thread = page.getByTestId("group-thread");
    const question = (n: number) => thread.getByText(`Question ${n}.`, { exact: true });
    await expect(question(40)).toBeVisible();
    await expect(question(1)).toHaveCount(0);
    await page.mouse.move(700, 400);
    await expect(async () => {
      await page.mouse.wheel(0, -3000);
      await expect(question(1)).toBeInViewport({ timeout: 200 });
    }).toPass({ timeout: 15_000 });
    await expect(thread.getByText(/^Question \d+\.$/)).toHaveCount(40);
    await expect(page.getByRole("button", { name: "Show earlier messages" })).toHaveCount(0);
    await shot(page, testInfo, "long-group-top");
  } finally {
    await removeCrew(request, [NAME]);
  }
});
