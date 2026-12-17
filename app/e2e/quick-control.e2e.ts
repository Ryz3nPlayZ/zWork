// Quick control's bar (its own window in the app; ?window=pilot here). The
// backend's run is replaced with a scripted stream that stays open like the
// real one, so a safety question waits for an answer the way it does live.
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./test";
import { shot } from "./helpers";

type Ev = Record<string, unknown>;

/** Scripts each run's stream (the last script repeats) and records what the bar sends back. */
async function openBar(page: Page, scripts: Ev[][], opts: { dark?: boolean; mode?: "guide" | "act" } = {}) {
  await page.addInitScript(
    ({ scripts, dark, mode }) => {
      localStorage.setItem("zwork.theme", dark ? "dark" : "light");
      if (mode) localStorage.setItem("zwork.pilot.mode", mode);
      const w = window as any;
      w.__pilot = { runs: [] as unknown[], answers: [] as unknown[], stops: 0, close: null as null | (() => void) };
      const real = window.fetch.bind(window);
      window.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input instanceof Request ? input.url : input);
        if (url.endsWith("/api/pilot/run")) {
          w.__pilot.runs.push(JSON.parse(String(init?.body)));
          const events = scripts[Math.min(w.__pilot.runs.length, scripts.length) - 1];
          const enc = new TextEncoder();
          const body = new ReadableStream({
            start(c) {
              for (const e of events) c.enqueue(enc.encode(`data: ${JSON.stringify(e)}\n\n`));
              // Open until the bar answers or stops, like a run waiting on a question.
              w.__pilot.close = () => {
                c.enqueue(enc.encode(`data: ${JSON.stringify({ type: "end" })}\n\n`));
                c.close();
              };
              if (events.some((e) => e.type === "end")) c.close();
            },
          });
          return new Response(body, { headers: { "content-type": "text/event-stream" } });
        }
        if (url.endsWith("/api/pilot/answer")) {
          const a = JSON.parse(String(init?.body));
          w.__pilot.answers.push(a);
          w.__pilot.close?.();
          return new Response(JSON.stringify({ ok: true }));
        }
        if (url.endsWith("/api/pilot/stop")) {
          w.__pilot.stops += 1;
          w.__pilot.close?.();
          return new Response(JSON.stringify({ ok: true }));
        }
        return real(input, init);
      };
    },
    { scripts, dark: !!opts.dark, mode: opts.mode },
  );
  await page.goto("/?window=pilot");
  const box = page.getByRole("textbox", { name: "What should zWork do?" });
  await expect(box).toBeVisible({ timeout: 30_000 });
  await expect(box).toBeFocused();
  return box;
}

const pilot = (page: Page) => page.evaluate(() => (window as any).__pilot);

async function axe(page: Page) {
  const r = await new AxeBuilder({ page }).include('[data-testid="pilot-bar"]').withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.length}`)).toEqual([]);
}

test("Show me answers and lists where to click, without doing anything", async ({ page }, testInfo) => {
  const answer =
    "Your profile photo is under Settings, then Account. Pick the round picture at the top to change it; a really long answer like this one wraps inside the bar instead of running off the side of the window.";
  const box = await openBar(page, [[
    { type: "read", app: "Slack", window: "General", elements: 84 },
    { type: "say", text: answer },
    { type: "point", element: 4, label: "Settings", frame: { x: 40, y: 80, w: 90, h: 24 } },
    { type: "point", element: 9, label: "Account", frame: null },
    { type: "done", text: "" },
    { type: "end" },
  ]]);
  await page.setViewportSize({ width: 584, height: 400 });
  await box.fill("where do I change my profile photo");
  await box.press("Enter");

  await expect(page.getByText(answer)).toBeVisible();
  await expect(page.getByRole("button", { name: "Settings" })).toBeEnabled();
  // An element that isn't on screen can't be ringed, so it isn't offered.
  await expect(page.getByRole("button", { name: "Account" })).toBeDisabled();
  const runs = (await pilot(page)).runs;
  expect(runs).toEqual([{ task: "where do I change my profile photo", mode: "guide" }]);
  // Ready for the next question, and nothing runs sideways out of the bar.
  await expect(box).toBeEnabled();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await shot(page, testInfo, "show-me-light");
  await axe(page);
});

test("Do it stops at a risky step until you choose, and Stop says no", async ({ page }, testInfo) => {
  const box = await openBar(
    page,
    [[
      { type: "read", app: "Mail", window: "New message", elements: 40 },
      { type: "step", action: 'Type "See you at 3" into "Message"' },
      { type: "ask", id: "q1", action: 'Press "Send"', reason: "presses Send", frame: { x: 900, y: 60, w: 60, h: 28 } },
    ]],
    { dark: true, mode: "act" },
  );
  await expect(page.getByRole("tab", { name: "Do it" })).toHaveAttribute("aria-selected", "true");
  await box.fill("reply see you at 3");
  await box.press("Enter");

  const question = page.getByRole("alertdialog", { name: "Check before this step" });
  await expect(question).toBeVisible();
  await expect(question.getByText('Press "Send"?')).toBeVisible();
  // Going ahead takes a deliberate choice: the keyboard lands on Stop.
  await expect(question.getByRole("button", { name: "Stop" })).toBeFocused();
  await shot(page, testInfo, "do-it-question-dark");
  await axe(page);

  await page.keyboard.press("Enter");
  await expect(question).toHaveCount(0);
  await expect.poll(async () => (await pilot(page)).answers).toEqual([{ id: "q1", allow: false }]);
  await expect(box).toBeEnabled();
  await expect(box).toBeFocused();
});

test("Go ahead answers yes; Esc stops a run, then closes", async ({ page }) => {
  const box = await openBar(
    page,
    [
      [{ type: "ask", id: "q2", action: 'Press "Delete"', reason: "presses Delete", frame: null }],
      [{ type: "read", app: "Calendar", window: "", elements: 30 }],
    ],
    { mode: "act" },
  );
  await box.fill("delete the draft");
  await box.press("Enter");
  await page.getByRole("button", { name: "Go ahead" }).click();
  await expect.poll(async () => (await pilot(page)).answers).toEqual([{ id: "q2", allow: true }]);

  // A run with no question: Esc stops it.
  await box.fill("open my calendar");
  await box.press("Enter");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await pilot(page)).stops).toBe(1);
  await expect(box).toBeEnabled();
});
