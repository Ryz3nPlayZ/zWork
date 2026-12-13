// Mail through the Gmail connection: with no Google sign-in built into the
// app, Mail follows Gmail in Connected apps (zWork Cloud). Real UI and
// backend; zWork Cloud is the fake in fake-cloud.mjs and the sign-in a stand-in.
import AxeBuilder from "@axe-core/playwright";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, shot } from "./helpers";
import { CLOUD_MAIL } from "./fake-cloud.mjs";

const backendPort = Number(process.env.E2E_BACKEND_PORT || 8799);
const backend = `http://127.0.0.1:${backendPort}`;
const cloud = `http://127.0.0.1:${Number(process.env.E2E_CLOUD_PORT || backendPort + 2)}/api/composio`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };

async function setGmail(request: APIRequestContext, connected: boolean) {
  await request.post(`${cloud}/__e2e/gmail`, { data: { connected } });
}

async function signIn(request: APIRequestContext, token: string) {
  await request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: token } } });
}

/** Disconnect Gmail and sign out, leaving the backend with no mail for later tests. */
async function cleanUp(request: APIRequestContext) {
  await setGmail(request, false);
  await request.get(`${backend}/api/composio/status`, { headers });
  await request.get(`${backend}/api/mail/status`, { headers });
  await signIn(request, "");
}

async function openMail(page: Page) {
  await page.getByRole("button", { name: "Mail", exact: true }).click();
}

// Mail is hidden from the shipped app for now (its work continues on the
// `develop` branch, where these two tests run). They are skipped here because
// there is no Mail page to open.
test.skip("Mail asks for Gmail in Connected apps, then shows it once connected there", async ({ page, request }, testInfo) => {
  test.setTimeout(60_000);
  await setGmail(request, false);
  await signIn(request, "e2e-stand-in");
  try {
    await openApp(page, { waitForModel: false });
    await openMail(page);

    // No Google sign-in in this build: point to Connected apps, not a sign-in button.
    await expect(page.getByText("Connect Gmail in Connected apps.")).toBeVisible();
    await expect(page.getByText(/last 30 days of your mail/)).toBeVisible();
    await expect(page.getByRole("button", { name: "Connect Gmail" })).toHaveCount(0);
    await shot(page, testInfo, "mail-not-connected");

    // The person connects Gmail there; Connected apps refreshes and Mail picks it up.
    await setGmail(request, true);
    await page.getByRole("button", { name: "Open Connected apps" }).click();
    await expect(page.getByRole("heading", { name: "Connected apps" }).first()).toBeVisible();
    await openMail(page);

    await expect(page.getByText(CLOUD_MAIL.subjects[0], { exact: true })).toBeVisible({ timeout: 20_000 });
    await expect(page.getByText(CLOUD_MAIL.subjects[1], { exact: true })).toBeVisible();
    await expect(page.getByText(new RegExp(`${CLOUD_MAIL.email} · 2 messages from the last 30 days`))).toBeVisible();
    // Gmail came through Connected apps, so it's disconnected there, and Mail's menu doesn't offer Disconnect Gmail.
    await page.getByRole("main").getByRole("button", { name: "More actions" }).click();
    await expect(page.getByRole("menuitem", { name: "Clear cached mail" })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: "Disconnect Gmail" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await shot(page, testInfo, "mail-via-connection");

    // Disconnecting Gmail there removes the copy here.
    await setGmail(request, false);
    await request.get(`${backend}/api/composio/status`, { headers });
    await page.reload();
    await openMail(page);
    await expect(page.getByRole("button", { name: "Open Connected apps" })).toBeVisible();
    const list = await request.get(`${backend}/api/mail/messages`, { headers });
    expect((await list.json()).messages ?? []).toEqual([]);
  } finally {
    await cleanUp(request);
  }
});

test.skip("Mail's Connected apps prompt fits a short dark window and passes contrast", async ({ page, request }, testInfo) => {
  await setGmail(request, false);
  await signIn(request, "e2e-stand-in");
  try {
    await page.setViewportSize({ width: 900, height: 520 });
    await openApp(page, { dark: true, waitForModel: false });
    await openMail(page);
    const button = page.getByRole("button", { name: "Open Connected apps" });
    await expect(button).toBeVisible();
    await button.scrollIntoViewIfNeeded();
    await expectInsideViewport(page, button, "Open Connected apps button");
    await shot(page, testInfo, "mail-not-connected-dark-short");
    const scan = await new AxeBuilder({ page }).include("main").withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
    expect(scan.violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target} ${n.failureSummary}`))).toEqual([]);
  } finally {
    await cleanUp(request);
  }
});

test("Mail is not in the app, even with Gmail connected", async ({ page, request }) => {
  test.setTimeout(60_000);
  await setGmail(request, true);
  await signIn(request, "e2e-stand-in");
  try {
    await openApp(page, { waitForModel: false });
    await expect(page.getByRole("button", { name: "Notes", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Mail", exact: true })).toHaveCount(0);
    // Home doesn't offer to connect Gmail or list mail either.
    await page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "Home", exact: true }).click();
    await expect(page.getByRole("button", { name: "Refresh" })).toBeVisible();
    await expect(page.getByText(/Connect Gmail to see|waiting on you/i)).toHaveCount(0);
  } finally {
    await cleanUp(request);
  }
});
