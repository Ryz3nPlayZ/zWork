// The backend saves streamed text in batches (THE-102). A reload reads the
// chat from its file and then follows the live reply from that moment, so
// the file must hold every word so far: no gap where an unsaved part was.
// (Stop has no e2e: the run's end saves the text anyway, so the test passed
// with the Stop save removed. The unit test covers the Stop endpoint.)
import { expect, test } from "./test";
import { SLOW_PARTS } from "./fake-model.mjs";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";
import type { Page } from "@playwright/test";

/** The part numbers the reply shows, in order. */
async function shownParts(page: Page): Promise<number[]> {
  const text = await page.getByText(/part1\. /).last().innerText();
  return [...text.matchAll(/part(\d+)\./g)].map((m) => Number(m[1]));
}

function expectNoGap(parts: number[]) {
  expect(parts, "the reply starts at the beginning").not.toHaveLength(0);
  expect(parts, "no part is missing or repeated").toEqual(parts.map((_, i) => i + 1));
}

/** Reloads the window and opens the chat again: the app reads it from the backend's file. */
async function reloadAndReopen(page: Page) {
  await page.reload();
  await page.getByRole("button", { name: /^(E2E chat|\[e2e:slow\])/ }).first().click();
}

test.beforeEach(async ({ page }) => {
  await openApp(page);
});

test("reloading mid-reply shows all of the reply so far", async ({ page }, testInfo) => {
  await send(page, "[e2e:slow] Count for me.");
  await expect(page.getByText(/part12\./)).toBeVisible({ timeout: 30_000 });

  await reloadAndReopen(page);
  // Still streaming, and nothing between the last save and now went missing.
  await expect(page.getByText(/part1\. /)).toBeVisible();
  expectNoGap(await shownParts(page));
  await shot(page, testInfo, "live-reply-back-mid-stream");

  await waitForTurnEnd(page);
  await expect(page.getByText(new RegExp(`part${SLOW_PARTS}\\.`))).toBeVisible();
  expectNoGap(await shownParts(page));
});
