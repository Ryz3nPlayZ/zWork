// THE-121: a scheduled job held every email for an OK, every time, so the Inbox
// became a to-do list. Now "Approve and don't ask again" lets that one job send
// to that one person on its own, once per run, and the job's settings take it back.
// Real job, real Inbox, real approval; Gmail is the fake in fake-cloud.mjs.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

const backendPort = Number(process.env.E2E_BACKEND_PORT || 8799);
const backend = `http://127.0.0.1:${backendPort}`;
const cloud = `http://127.0.0.1:${Number(process.env.E2E_CLOUD_PORT || backendPort + 2)}/api/composio`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const OFFER = "Gmail: send email to sam@acme.example";

const sent = async (request: APIRequestContext) => ((await (await request.get(`${cloud}/__e2e/sent`)).json()).sent as unknown[]).length;
const inbox = async (request: APIRequestContext, job: string) =>
  (await (await request.get(`${backend}/api/inbox`, { headers })).json()).items.filter((i: { task_id: string }) => i.task_id === job);

for (const { dark, width, height } of [
  { dark: false, width: 1280, height: 800 },
  { dark: true, width: 900, height: 560 },
]) {
  test(`a job sends on its own after one yes, until it's taken back (${dark ? "dark, short" : "light"})`, async ({ page, request }, testInfo) => {
    test.setTimeout(120_000);
    await page.setViewportSize({ width, height });
    await request.post(`${cloud}/__e2e/gmail`, { data: { connected: true } });
    await request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: "e2e-stand-in" } } });
    const title = `Weekly report ${dark ? "dark" : "light"}`;
    const { task: { id } } = await (await request.post(`${backend}/api/schedules`, { headers, data: { title, prompt: "[e2e:weekly-mail] Send Sam the weekly report", daily_time: "03:00" } })).json();
    /** Runs the job and waits for that run to end. */
    const run = async () => {
      const last = async () => (await (await request.get(`${backend}/api/schedules`, { headers })).json()).tasks.find((t: { id: string }) => t.id === id);
      const before = (await last()).last_run_at;
      await request.post(`${backend}/api/schedules/${id}/run`, { headers });
      await expect.poll(async () => { const t = await last(); return !t.running && t.last_run_at !== before; }, { timeout: 30_000 }).toBe(true);
    };
    try {
      const start = await sent(request);
      await run();
      expect(await sent(request), "held for an OK").toBe(start);

      await openApp(page, { dark, waitForModel: false });
      await page.getByRole("button", { name: /^Inbox/ }).first().click();
      const waiting = page.getByRole("button", { name: "Approve and don’t ask again" }).first();
      await expect(waiting).toBeVisible();
      await waiting.scrollIntoViewIfNeeded();
      await shot(page, testInfo, `standing-offer-${dark ? "dark" : "light"}`);
      await waiting.click();
      const sure = page.getByRole("alertdialog", { name: "Stop asking for this?" });
      await expect(sure).toContainText(OFFER);
      await expectInsideViewport(page, sure);
      await shot(page, testInfo, `standing-confirm-${dark ? "dark" : "light"}`);

      // Thinking better of it changes nothing.
      await sure.getByRole("button", { name: "Cancel" }).click();
      expect(await sent(request)).toBe(start);
      await waiting.click();
      await sure.getByRole("button", { name: "Approve and don’t ask again" }).click();
      await expect.poll(() => sent(request), "this one goes out now").toBe(start + 1);

      await run();
      expect(await sent(request), "the next run sends by itself").toBe(start + 2);
      expect((await inbox(request, id)).filter((i: { pending_action?: unknown }) => i.pending_action), "nothing waits").toEqual([]);

      // Taken back in the job's settings.
      await page.reload();
      await page.getByRole("button", { name: "Scheduled", exact: true }).first().click();
      await page.getByRole("button", { name: new RegExp(title) }).first().click();
      await expect(page.getByText(`Does without asking: ${OFFER}`)).toBeVisible();
      await page.getByRole("button", { name: "Edit", exact: true }).click();
      const edit = page.getByRole("dialog", { name: "Edit scheduled task" });
      await expect(edit.getByLabel("Repeat"), "made to run every day").toHaveValue("daily");
      const askAgain = edit.getByRole("button", { name: `Ask me again: ${OFFER}` });
      await askAgain.scrollIntoViewIfNeeded();
      await expect(edit.getByText(OFFER)).toBeVisible();
      await shot(page, testInfo, `standing-settings-${dark ? "dark" : "light"}`);
      const results = await new AxeBuilder({ page }).include('[role="dialog"]').withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
      expect(results.violations.map((v) => `${v.id}: ${v.nodes[0]?.target}`)).toEqual([]);
      await askAgain.click();
      await expect(edit.getByText(OFFER)).toHaveCount(0);
      await run();
      expect(await sent(request), "held again").toBe(start + 2);
      expect((await inbox(request, id)).filter((i: { pending_action?: unknown }) => i.pending_action)).toHaveLength(1);
    } finally {
      await request.delete(`${backend}/api/schedules/${id}`, { headers });
      await request.post(`${cloud}/__e2e/gmail`, { data: { connected: false } });
      await request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: "" } } });
    }
  });
}
