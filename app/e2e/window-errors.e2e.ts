// Errors outside React rendering (THE-187): an uncaught error in a handler
// or timer, and a rejected promise, reach the local backend's error-report
// route once each. ResizeObserver noise doesn't.
import { expect, test } from "./test";
import { openApp } from "./helpers";

test("uncaught errors and rejected promises are reported once each", async ({ page }) => {
  const sent: { message: string; component: string }[] = [];
  await page.route("**/api/errors/render", async (route) => {
    sent.push(route.request().postDataJSON());
    await route.fulfill({ status: 204 });
  });
  await openApp(page, { waitForModel: false });

  await page.evaluate(() => {
    for (let i = 0; i < 2; i++) {
      setTimeout(() => {
        throw new TypeError("e2e timer failure");
      });
    }
    void Promise.reject(new Error("e2e promise failure"));
    void Promise.reject("Dear Ana, private words");
    window.dispatchEvent(new ErrorEvent("error", { message: "ResizeObserver loop limit exceeded" }));
  });

  await expect.poll(() => sent.length).toBeGreaterThanOrEqual(3);
  // Nothing else trickles in after the first three.
  await page.waitForTimeout(500);
  expect(sent).toEqual(
    expect.arrayContaining([
      { message: "TypeError: e2e timer failure", component: "window" },
      { message: "Error: e2e promise failure", component: "promise" },
      { message: "Unhandled rejection: string", component: "promise" },
    ]),
  );
  expect(sent).toHaveLength(3);
});
