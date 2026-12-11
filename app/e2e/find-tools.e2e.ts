// Big connectors load on demand (THE-155): a connected MCP server with many
// tools starts with them off, so they don't fill every request; the agent
// searches with find_tools and the tool it needs is switched on for the rest
// of the task. Real backend and a real stdio MCP server (fake-mcp.mjs); the
// fake model checks which tools each request offers.
import { fileURLToPath } from "node:url";
import { expect, test } from "./test";
import { REPLIES } from "./fake-model.mjs";
import { openApp, send, shot, waitForTurnEnd } from "./helpers";

const backend = `http://127.0.0.1:${process.env.E2E_BACKEND_PORT || 8799}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const server = "e2e-calendar";
const script = fileURLToPath(new URL("./fake-mcp.mjs", import.meta.url));

test.beforeEach(async ({ request }) => {
  const res = await request.post(`${backend}/api/mcp/servers`, {
    headers,
    data: { name: server, config: { command: process.execPath, args: [script] } },
  });
  expect(res.ok(), await res.text()).toBeTruthy();
});

test.afterEach(async ({ request }) => {
  await request.delete(`${backend}/api/mcp/servers/${encodeURIComponent(server)}`, { headers });
});

test("a big connector's tools start off and find_tools switches on the one needed", async ({ page }, testInfo) => {
  test.setTimeout(60_000);
  await openApp(page);
  await send(page, "[e2e:find-tools] What's on my calendar today?");

  await expect(page.getByText(REPLIES.calendarRead).last()).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);
  await expect(page.getByText(REPLIES.toolsStartedOn)).toHaveCount(0);
  await expect(page.getByText(REPLIES.toolNotFound)).toHaveCount(0);
  await shot(page, testInfo, "find-tools");
});
