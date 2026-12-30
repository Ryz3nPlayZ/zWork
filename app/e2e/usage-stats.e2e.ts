// Settings > Privacy promises that usage stats never carry messages or file
// names. Chats are named after the first message, so a click on one in the
// sidebar must not send its name. The real analytics library runs here with
// the app's own options; what it tries to send is caught before it leaves.
import { expect, test } from "./test";
import { openApp, send, waitForTurnEnd } from "./helpers";

test("usage stats say something was clicked, never what it said", async ({ page }) => {
  const sent: string[] = [];
  await page.route(/posthog\.com/, async (route) => {
    sent.push(route.request().postData() ?? "");
    await route.fulfill({ json: { status: 1 } });
  });
  await openApp(page);
  await send(page, "Severance offer for Ana Kowalski");
  await waitForTurnEnd(page);
  // Clicks count once the library has fetched its settings.
  const ready = page.waitForResponse(/posthog\.com\/array\/.*\/config\?/);
  await page.evaluate(async () => {
    const load = (path: string) => import(/* @vite-ignore */ path);
    const { posthogOptions } = await load("/src/lib/posthog.ts");
    const { default: posthog } = await load("/@id/posthog-js");
    posthog.init("phc_test", {
      ...posthogOptions,
      disable_compression: true, // readable here
      opt_out_useragent_filter: true, // it ignores automated browsers otherwise
    });
  });
  await ready;

  // The chat in the sidebar (the test model names it after its reply), then the message.
  await page.getByRole("button", { name: /^Hello from the test model/ }).first().click();
  await page.getByText("Severance offer for Ana Kowalski").last().click();

  const events = () => sent.map((s) => decodeURIComponent(s)).join("\n");
  await expect.poll(events, { timeout: 15_000 }).toContain("$autocapture");
  expect(events()).not.toContain("Severance");
  expect(events()).not.toContain("Kowalski");
  expect(events()).not.toContain("Hello from the test model");
});
