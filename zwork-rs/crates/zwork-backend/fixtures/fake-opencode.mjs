// A stand-in for OpenCode, found by the app as `opencode` (fixtures/bin), so
// the tests need no real one, no account and no network. It speaks the same
// protocol over its input and output (recorded from OpenCode 1.19.6). Used by
// the end-to-end tests and by the backend's own (agent/harness_turn/other_app.rs).
//
// What it does depends on a marker in the newest message:
//
//   [oc:step]       thinks, runs one command (asks first), then answers
//   [oc:write PATH] writes "hello" to PATH (asks first), then answers
//   [oc:mail]       uses a connector of its own (asks first)
//   [oc:todo]       makes a to-do list
//   [oc:slow]       counts part1 to part40, one every 200 ms
//   [oc:hang]       says "Working on it." and never finishes
//   [oc:die]        says "Half an ans" and closes
//   [oc:signed-out] [oc:bad-key]  refuses
//   anything else   repeats the message, and says whether it remembers more
//
// With a file named fake-opencode.log in its folder, it writes down every
// message it gets there.
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";

if (process.argv[2] === "models") {
  const all = [["free/quick", "Quick"], ["free/careful", "Careful"], ["mine/big-one", "Big One"]];
  for (const [id, name] of all) console.log(`${id}\n${JSON.stringify({ id: id.split("/")[1], name }, null, 2)}`);
  process.exit();
}

const say = (msg) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...msg })}\n`);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const waiting = new Map();
let folder = process.cwd();
let config = { model: "free/quick", mode: "build" };
let remembers = false;
let stopped = () => {};
let asked = 0;

const log = (msg) => {
  const file = path.join(folder, "fake-opencode.log");
  if (fs.existsSync(file)) fs.appendFileSync(file, `${JSON.stringify({ pid: process.pid, ...msg })}\n`);
};
const options = () => ({
  configOptions: Object.entries(config).map(([id, currentValue]) => ({ id, currentValue, type: "select" })),
});

async function reply(sessionId, blocks) {
  const text = blocks.filter((b) => b.type === "text").map((b) => b.text).join("\n");
  const newest = blocks.filter((b) => b.type === "text").at(-1)?.text ?? "";
  const update = (sessionUpdate, rest) => say({ method: "session/update", params: { sessionId, update: { sessionUpdate, ...rest } } });
  const write = (t) => update("agent_message_chunk", { content: { type: "text", text: t } });
  // One step: announced empty, then with its details, then asked about.
  const step = async (title, kind, rawInput, question, run) => {
    const toolCallId = `call_${process.pid}_${++asked}`;
    const locations = rawInput.filePath ? [{ path: rawInput.filePath }] : [];
    update("tool_call", { toolCallId, title, kind, status: "pending", locations: [], rawInput: {} });
    update("tool_call_update", { toolCallId, title, kind, status: "in_progress", locations, rawInput });
    if (question) {
      const id = 9000 + asked;
      const answer = new Promise((r) => waiting.set(id, r));
      const options = [
        { optionId: "once", kind: "allow_once", name: "Allow once" },
        { optionId: "always", kind: "allow_always", name: "Always allow" },
        { optionId: "reject", kind: "reject_once", name: "Reject" },
      ];
      say({ id, method: "session/request_permission", params: { sessionId, toolCall: { toolCallId, kind, status: "pending", locations, ...question }, options } });
      if ((await answer).outcome.optionId !== "once") {
        update("tool_call_update", { toolCallId, title, kind, status: "failed", rawInput, content: [{ type: "content", content: { type: "text", text: "rejected" } }] });
        return false;
      }
    }
    const output = run();
    update("tool_call_update", { toolCallId, title, status: "completed", content: [{ type: "content", content: { type: "text", text: output } }], rawOutput: { output } });
    return true;
  };

  if (newest.includes("[oc:step]")) {
    update("agent_thought_chunk", { content: { type: "text", text: "I should look first." } });
    write("Let me check. ");
    const ran = await step("bash", "execute", { command: "echo from-opencode && rm -rf old-notes", cwd: folder }, { title: "echo from-opencode" }, () => "from-opencode\n");
    write(ran ? "It says **from-opencode**." : "All right, I left it alone.");
  } else if (newest.includes("[oc:write ")) {
    const filePath = newest.match(/\[oc:write ([^\]]+)\]/)[1];
    const full = path.resolve(folder, filePath);
    const done = await step("write", "edit", { filePath, content: "hello\n" }, { title: filePath, locations: [{ path: full }], rawInput: { filepath: full, diff: "+hello" } }, () => {
      fs.writeFileSync(full, "hello\n");
      return "Wrote file successfully.";
    });
    write(done ? "The file is saved." : "I didn't write it.");
  } else if (newest.includes("[oc:mail]")) {
    const sent = await step("mail_send_message", "other", { to: "sam@example.com" }, { title: "mail_send_message", rawInput: {} }, () => "sent");
    write(sent ? "Sent." : "Not sent.");
  } else if (newest.includes("[oc:todo]")) {
    const todos = [{ content: "Read the notes", status: "completed", priority: "high" }, { content: "Write the summary", status: "in_progress", priority: "high" }];
    await step("todowrite", "other", { todos }, null, () => "ok");
    write("That's the plan.");
  } else if (newest.includes("[oc:slow]")) {
    for (let i = 1; i <= 40; i++) {
      write(`part${i}. `);
      await wait(200);
    }
  } else if (newest.includes("[oc:hang]")) {
    write("Working on it.");
    await new Promise((r) => (stopped = r));
    return { result: { stopReason: "cancelled" } };
  } else if (newest.includes("[oc:die]")) {
    write("Half an ans");
    await wait(50);
    process.exit(1);
  } else if (newest.includes("[oc:signed-out]")) {
    return { error: { code: -32000, message: "Authentication required" } };
  } else if (newest.includes("[oc:bad-key]")) {
    return { error: { code: -32603, message: "Internal error: 500 Invalid API key" } };
  } else {
    const told = text.includes("<earlier-conversation>") ? " I was told what came before." : "";
    write(`OpenCode (${config.model}, ${config.mode}) heard: ${newest}.${remembers ? " I remember this chat." : ""}${told}`);
  }
  remembers = true;
  return { result: { stopReason: "end_turn", usage: { inputTokens: 12, outputTokens: 3, totalTokens: 15 } } };
}

for await (const line of readline.createInterface({ input: process.stdin })) {
  const { id, method, params, result } = JSON.parse(line);
  if (params?.cwd) folder = params.cwd;
  log({ method, params, result, rules: method === "initialize" ? process.env.OPENCODE_PERMISSION : undefined });
  if (!method) waiting.get(id)?.(result);
  else if (method === "initialize") {
    say({ id, result: { protocolVersion: 1, agentCapabilities: { sessionCapabilities: { resume: {} } }, agentInfo: { name: "OpenCode", version: "0" } } });
  } else if (method === "session/new") say({ id, result: { sessionId: `ses_${process.pid}`, ...options() } });
  else if (method === "session/resume") {
    remembers = true;
    say({ id, result: options() });
  } else if (method === "session/set_config_option") {
    if (params.value.endsWith("/gone")) say({ id, error: { code: -32602, message: "Invalid params: model not found" } });
    else {
      config = { ...config, [params.configId]: params.value };
      say({ id, result: options() });
    }
  } else if (method === "session/prompt") reply(params.sessionId, params.prompt).then((answer) => say({ id, ...answer }));
  else if (method === "session/cancel") stopped();
}
