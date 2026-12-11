// A tiny MCP server over stdio for the end-to-end tests: a calendar with 12
// tools, enough that zWork keeps them off until find_tools switches on the
// ones a task needs. Only list_events does anything.
//
// Usage: node e2e/fake-mcp.mjs   (speaks newline-delimited JSON-RPC)
import readline from "node:readline";

export const EVENTS_TEXT = "Standup at 9:00, Design review at 14:00";

const NAMES = [
  ["list_events", "List the events on the calendar for a day."],
  ["create_event", "Create a new event on the calendar."],
  ["update_event", "Change the time or title of an event."],
  ["delete_event", "Delete an event from the calendar."],
  ["get_free_busy", "Show when people are free or busy."],
  ["list_calendars", "List the calendars you can see."],
  ["share_calendar", "Share a calendar with someone."],
  ["add_attendee", "Invite someone to an event."],
  ["remove_attendee", "Remove someone from an event."],
  ["set_reminder", "Set a reminder before an event."],
  ["list_reminders", "List reminders."],
  ["export_calendar", "Export a calendar as an ICS file."],
];
const tools = NAMES.map(([name, description]) => ({
  name,
  description,
  inputSchema: { type: "object", properties: {} },
  annotations: { readOnlyHint: name.startsWith("list_") || name.startsWith("get_") },
}));

if (import.meta.url === `file://${process.argv[1]}`) {
  const reply = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");
  readline.createInterface({ input: process.stdin }).on("line", (line) => {
    let msg;
    try { msg = JSON.parse(line); } catch { return; }
    if (msg.id === undefined) return; // notifications
    if (msg.method === "initialize") {
      return reply(msg.id, {
        protocolVersion: msg.params?.protocolVersion || "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "e2e-calendar", version: "1.0.0" },
      });
    }
    if (msg.method === "tools/list") return reply(msg.id, { tools });
    if (msg.method === "tools/call") {
      const text = msg.params?.name === "list_events" ? EVENTS_TEXT : "Not in this test.";
      return reply(msg.id, { content: [{ type: "text", text }] });
    }
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "no such method" } }) + "\n");
  });
}
