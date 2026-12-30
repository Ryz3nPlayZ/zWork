// Meetings: record, stop, and get notes back, without the real speech model.
// Chromium's fake microphone (a beeping tone) stands in for a person talking,
// and the backend's ZWORK_FAKE_TRANSCRIPT (set in engine.mjs) stands in for
// whisper, so the flow is real from the button to the note on disk: the audio
// is streamed, the "transcript" goes to the fake model, the note is written.
import { mkdirSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import type { Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";

test.use({
  launchOptions: { args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"] },
  permissions: ["microphone"],
});

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

// One backend serves every test: a test that fails mid-recording mustn't leave
// the next one starting inside it.
test.afterEach(async ({ request }) => {
  const status = await (await request.get(`${backend}/api/meetings/status`, { headers })).json();
  if (status.recording) await request.post(`${backend}/api/meetings/${status.recording.id}/stop`, { headers });
  // Nor a meeting or calendar event a failed test left behind.
  const { meetings } = await (await request.get(`${backend}/api/meetings`, { headers })).json();
  for (const m of meetings ?? []) await request.delete(`${backend}/api/meetings/${m.id}`, { headers });
  const { events } = await (await request.get(`${backend}/api/events`, { headers })).json();
  for (const e of events) if (["Design review", "Budget"].includes(e.title)) await request.delete(`${backend}/api/events/${e.id}`, { headers });
});

const qaDir = new URL("../../qa-shots/meetings/", import.meta.url).pathname;

/** Screenshot into the report and into qa-shots/meetings/ for a person to look at. */
async function snap(page: Page, info: TestInfo, name: string) {
  await shot(page, info, name);
  mkdirSync(qaDir, { recursive: true });
  await page.screenshot({ path: `${qaDir}${name}.png` });
}

async function openMeetings(page: Page, dark = false) {
  await openApp(page, { dark, waitForModel: false });
  await page.getByRole("button", { name: "Meetings", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Meetings", level: 1 })).toBeVisible();
}

/** No contrast or naming problems on the Meetings page itself. */
async function expectAccessible(page: Page) {
  const result = await new AxeBuilder({ page }).include("main, [aria-label='Recording in progress']").withTags(["wcag2a", "wcag2aa"]).analyze();
  const found = result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
  expect(found).toEqual([]);
}

async function recordOne(page: Page, info: TestInfo, prefix: string) {
  await page.getByRole("button", { name: "Record a meeting" }).first().click();

  // Recording: impossible to miss, on the page and in the sidebar.
  const live = page.getByRole("region", { name: "Recording in progress" });
  await expect(live).toBeVisible();
  const indicator = page.getByTestId("recording-indicator");
  await expect(indicator).toBeVisible();
  await expect(indicator).toContainText(/0:0\d/);
  // a couple of seconds of "speech" from the fake microphone
  await page.waitForTimeout(2500);
  await snap(page, info, `${prefix}-recording`);

  // It keeps going while the person goes elsewhere, and can be stopped from there.
  await page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "Home" }).click();
  await expect(indicator).toBeVisible();
  await page.getByRole("button", { name: "Meetings", exact: true }).click();
  await live.getByRole("button", { name: "Stop and write notes" }).click();
  await expect(indicator).toHaveCount(0);

  const row = page.getByRole("button", { name: /Launch moves to Friday/ });
  await expect(row).toBeVisible({ timeout: 30_000 });
  return row;
}

test("record a meeting, read the notes, ask about it, delete it", async ({ page }, info) => {
  await openMeetings(page);
  await expect(page.getByText("No meetings yet")).toBeVisible();
  await snap(page, info, "empty-light");

  const row = await recordOne(page, info, "light");
  await snap(page, info, "list-light");

  // Search finds it by what was said, and not by something that wasn't.
  const search = page.getByRole("searchbox", { name: "Search meetings" });
  await search.fill("deck");
  await expect(row).toBeVisible();
  await search.fill("giraffes");
  await expect(page.getByText("No meetings match that search")).toBeVisible();
  await search.fill("");

  await row.click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Action items" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Transcript" })).toBeVisible();
  await expect(page.getByText("We agreed to move the launch to Friday.").first()).toBeVisible();
  await expectAccessible(page);
  await snap(page, info, "note-light");

  // Delete asks first; Cancel keeps it.
  await page.getByRole("button", { name: "Delete meeting" }).click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog).toContainText('Delete "Launch moves to Friday"?');
  await snap(page, info, "delete-confirm-light");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();

  // Ask zWork: a new chat with the meeting already named.
  await page.getByRole("button", { name: "Ask zWork about this" }).click();
  await expect(page.locator("textarea:visible").first()).toHaveValue(/About my meeting "Launch moves to Friday"/);

  // Back to it, and delete for real.
  await page.getByRole("button", { name: "Meetings", exact: true }).click();
  await page.getByRole("button", { name: /Launch moves to Friday/ }).click();
  await page.getByRole("button", { name: "Delete meeting" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("No meetings yet")).toBeVisible();
});

test("fix a meeting's title and notes, and the change stays", async ({ page }, info) => {
  await openMeetings(page);
  const row = await recordOne(page, info, "edit");
  await row.click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();

  await page.getByRole("button", { name: "Edit notes" }).click();
  const title = page.getByRole("textbox", { name: "Meeting title" });
  const notes = page.getByRole("textbox", { name: "Meeting notes" });
  await expect(notes).toBeFocused();
  await title.fill("Launch moves to Monday");
  await notes.press("ControlOrMeta+End");
  await notes.pressSequentially("\n\nAna books the room.");
  await expect(page.getByRole("status").filter({ hasText: /^Saved/ })).toBeVisible();
  await expectAccessible(page);
  await snap(page, info, "edit-light");

  // Done shows the notes again, with the change.
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("heading", { name: "Launch moves to Monday" })).toBeVisible();
  await expect(page.getByText("Ana books the room.")).toBeVisible();

  // It was saved: the list and a fresh open both show it.
  await page.getByRole("button", { name: "All meetings" }).click();
  const renamed = page.getByRole("button", { name: /Launch moves to Monday/ });
  await expect(renamed).toBeVisible();
  await renamed.click();
  await expect(page.getByText("Ana books the room.")).toBeVisible();

  // A blank title keeps the old one rather than leaving the meeting unnamed.
  await page.getByRole("button", { name: "Edit notes" }).click();
  await page.getByRole("textbox", { name: "Meeting title" }).fill("");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("heading", { name: "Launch moves to Monday" })).toBeVisible();
  await page.getByRole("button", { name: "All meetings" }).click();
  await expect(page.getByRole("button", { name: /Launch moves to Monday/ })).toBeVisible();

  await page.getByRole("button", { name: /Launch moves to Monday/ }).click();
  await page.getByRole("button", { name: "Delete meeting" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("No meetings yet")).toBeVisible();
});

test("Home records the meeting that's on, ties the recording to it, and opens it", async ({ page, request }, info) => {
  // A meeting on the zWork calendar that's on right now (kept inside today, so it works near midnight).
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  const now = new Date();
  const start = new Date(Math.max(now.getTime() - 5 * 60_000, new Date(now).setHours(0, 0, 0, 0)));
  const end = new Date(Math.min(now.getTime() + 55 * 60_000, new Date(now).setHours(23, 59, 0, 0)));
  const date = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  await request.post(`${backend}/api/events`, { headers, data: { title: "Design review", date, start_time: hm(start), end_time: hm(end) } });
  // The next meeting starts in a minute, nearer than the one that's on. It must not get the recording.
  const next = new Date(Math.min(now.getTime() + 60_000, new Date(now).setHours(23, 58, 0, 0)));
  await request.post(`${backend}/api/events`, { headers, data: { title: "Budget", date, start_time: hm(next), end_time: hm(end) } });

  // It's on now, so Home offers to record it, and the recording shows on Meetings.
  await openApp(page, { waitForModel: false });
  const home = page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "Home", exact: true });
  await home.click();
  await page.getByRole("button", { name: "Record Design review" }).click();
  const live = page.getByRole("region", { name: "Recording in progress" });
  await expect(live).toBeVisible();
  await page.waitForTimeout(2500); // a couple of seconds of "speech" from the fake microphone
  await live.getByRole("button", { name: "Stop and write notes" }).click();
  const row = page.getByRole("button", { name: /Launch moves to Friday/ });
  await expect(row).toBeVisible({ timeout: 30_000 });
  await row.click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();
  await expect(page.getByText("From your calendar: Design review")).toBeVisible();
  await expectAccessible(page);
  await snap(page, info, "calendar-light");

  // On Home, the meeting's row now opens its recording instead of offering another.
  await home.click();
  await expect(page.getByRole("button", { name: "Record Design review" })).toHaveCount(0);
  await page.getByRole("button", { name: "Open the recording of Design review" }).click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();
  await expect(page.getByText("From your calendar: Design review")).toBeVisible();

  await page.getByRole("button", { name: "Delete meeting" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("No meetings yet")).toBeVisible();
});

test("dark theme in a short window", async ({ page }, info) => {
  await page.setViewportSize({ width: 900, height: 520 });
  await openMeetings(page, true);
  const row = await recordOne(page, info, "dark-short");
  await snap(page, info, "list-dark-short");
  await row.click();
  await expect(page.getByRole("heading", { name: "Launch moves to Friday" })).toBeVisible();
  await expectAccessible(page);
  await snap(page, info, "note-dark-short");
  await page.getByRole("button", { name: "Delete meeting" }).click();
  const dialog = page.getByRole("alertdialog");
  await expectInsideViewport(page, dialog, "the delete confirmation");
  await snap(page, info, "delete-confirm-dark-short");
  await dialog.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("No meetings yet")).toBeVisible();
});

test("the sidebar closed still shows the recording", async ({ page }) => {
  await openMeetings(page);
  await page.getByRole("button", { name: "Record a meeting" }).first().click();
  await expect(page.getByTestId("recording-indicator")).toHaveCount(1);
  await page.waitForTimeout(2000); // long enough to have something to write up
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  const pill = page.getByTestId("recording-indicator");
  await expect(pill).toBeVisible();
  await expectInsideViewport(page, pill, "the recording light");
  await pill.getByRole("button", { name: "Stop recording" }).click();
  await expect(pill).toHaveCount(0);
  await page.getByRole("button", { name: "Expand sidebar" }).click();
  // the (very short) recording is written up too; clean it away
  const row = page.getByRole("button", { name: /Launch moves to Friday/ });
  await expect(row).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "Delete meeting" }).first().click({ force: true });
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("No meetings yet")).toBeVisible();
});

test("a refused microphone says how to fix it, and nothing is recorded", async ({ page }, info) => {
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException("denied", "NotAllowedError"));
  });
  await openMeetings(page);
  await page.getByRole("button", { name: "Record a meeting" }).first().click();
  await expect(page.getByRole("alert")).toContainText("privacy settings");
  await expect(page.getByTestId("recording-indicator")).toHaveCount(0);
  await snap(page, info, "mic-refused-light");
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});
