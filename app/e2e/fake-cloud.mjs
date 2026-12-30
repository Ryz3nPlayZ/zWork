// A stand-in for zWork Cloud's Connected apps (Composio) for the end-to-end
// tests: the backend's ZWORK_CLOUD_API_BASE points here, so nothing real is
// reached. Gmail starts disconnected; a test connects it with
//   POST /__e2e/gmail {"connected": true}
//   GET  /__e2e/sent  the emails sent through it
// Connected, it answers GMAIL_GET_PROFILE and GMAIL_FETCH_EMAILS with two
// made-up messages from today.
import http from "node:http";
import { roomsFake } from "./fake-rooms.mjs";

export const CLOUD_MAIL = {
  email: "e2e-person@example.com",
  subjects: ["Lunch on Friday?", "Your invoice for December"],
};

export function startFakeCloud(port) {
  let gmail = false;
  const rooms = roomsFake();
  const sent = []; // what Gmail was asked to send
  const send = (res, code, body) => {
    res.writeHead(code, { "content-type": "application/json" });
    res.end(JSON.stringify(body));
  };
  const message = (i, subject, from) => ({
    messageId: `e2e-msg-${i}`,
    threadId: `e2e-thread-${i}`,
    messageTimestamp: new Date(Date.now() - i * 3600_000).toISOString(),
    labelIds: ["INBOX", ...(i === 1 ? ["UNREAD"] : [])],
    subject,
    sender: from,
    to: CLOUD_MAIL.email,
    messageText: `${subject}: a message the e2e fake cloud made up.`,
    preview: { body: `${subject}: a message the e2e fake cloud made up.` },
  });
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (rooms(req, res, body, send)) return;
      const url = new URL(req.url, "http://x");
      const path = url.pathname.replace(/^\/api\/composio/, "");
      if (req.method === "POST" && path === "/__e2e/gmail") {
        gmail = !!JSON.parse(body || "{}").connected;
        return send(res, 200, { ok: true, gmail });
      }
      if (path === "/status") {
        return send(res, 200, { enabled: true, configured: true, available: true, connected_apps: gmail ? ["gmail"] : [], tool_count: 0, user_id: "e2e" });
      }
      if (path === "/accounts") {
        return send(res, 200, { accounts: gmail ? [{ app: "gmail", status: "ACTIVE", account_id: "e2e", app_name: "Gmail", icon: "", color: "" }] : [] });
      }
      if (path === "/tools") {
        const text = (description) => ({ type: "string", description });
        return send(res, 200, { tools: !gmail ? [] : [{
          name: "composio__GMAIL_SEND_EMAIL",
          description: "Send an email from the connected Gmail account.",
          parameters: { type: "object", required: ["recipient_email"], properties: { recipient_email: text("Who it goes to"), subject: text("Subject"), body: text("Body") } },
        }] });
      }
      if (path === "/__e2e/sent") return send(res, 200, { sent });
      const exec = path.match(/^\/tools\/execute\/(\w+)$/);
      if (exec && !gmail) return send(res, 200, { successful: false, error: "Gmail isn't connected" });
      if (exec?.[1] === "GMAIL_SEND_EMAIL") {
        sent.push(JSON.parse(body || "{}"));
        return send(res, 200, { successful: true, data: { id: `e2e-sent-${sent.length}` } });
      }
      if (exec?.[1] === "GMAIL_GET_PROFILE") return send(res, 200, { successful: true, data: { emailAddress: CLOUD_MAIL.email } });
      if (exec?.[1] === "GMAIL_FETCH_EMAILS") {
        const messages = [message(1, CLOUD_MAIL.subjects[0], "Ana Diaz <ana@example.com>"), message(2, CLOUD_MAIL.subjects[1], "Billing <billing@example.com>")];
        return send(res, 200, { successful: true, data: { messages, nextPageToken: "" } });
      }
      send(res, 404, { error: "not in the e2e fake cloud" });
    });
  });
  server.listen(port, "127.0.0.1");
  return server;
}
