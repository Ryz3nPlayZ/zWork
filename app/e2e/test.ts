// `test` for every spec: Playwright's, plus a failure note in the log.
// When a test fails, it prints what the page showed and the browser's console
// errors, so a failure can be understood from the CI log alone (screenshots
// and traces are in the e2e-report artifact too).
import { test as base, expect } from "@playwright/test";

export const test = base.extend<{ failureNote: void }>({
  failureNote: [
    async ({ page }, use, testInfo) => {
      const errors: string[] = [];
      page.on("console", (m) => {
        if (m.type() === "error") errors.push(m.text().slice(0, 300));
      });
      page.on("pageerror", (e) => errors.push(`page error: ${e.message.slice(0, 300)}`));
      await use();
      if (testInfo.status === testInfo.expectedStatus) return;
      const text = await page
        .evaluate(() => document.body?.innerText ?? "")
        .catch(() => "(page closed)");
      console.log(
        [
          `--- ${testInfo.title}: what the page showed ---`,
          text.replace(/\n{3,}/g, "\n\n").slice(0, 1500),
          `--- console errors (${errors.length}) ---`,
          ...errors.slice(-10),
          "---",
        ].join("\n"),
      );
    },
    { auto: true },
  ],
});

export { expect };
