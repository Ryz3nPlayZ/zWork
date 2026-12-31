// A tiny OpenAI-compatible model server for the end-to-end tests.
//
// The tests talk to the real zWork backend; the backend talks to this server
// instead of a real model, so every run is free, offline and the same each
// time. What it answers depends on a marker in the newest user message:
//
//   [e2e:tool]  calls the bash tool (echo e2e-tool-ok), then reports back
//   [e2e:file]  calls the write tool to save e2e-report.md, then names it
//   [e2e:csv]   same, with a table: e2e-sales.csv (a quoted comma in a cell)
//   [e2e:html]  same, with a web page: e2e-page.html, whose script writes
//                its heading and tries to reach the app, its storage and the network
//   [e2e:styled-page]  saves e2e-style.css, then e2e-styled.html that links it
//                as ./e2e-style.css (relative assets in the web page preview)
//   [e2e:widgets]  saves the Home widgets in fixtures/widgets.mjs with
//                save_widget, one per step (written the way models did before
//                the house style: own fonts and greys, a repeated title)
//   "Add this to my Home as a widget." (the Add to Home button): saves
//                E2E_SPEC_WIDGET, a widget written as a spec, then confirms
//   [e2e:long]  a long markdown answer (headings, list, table, code)
//   [e2e:visuals]  a reply with diagrams and charts: the physics flowchart
//                from the owner's screenshot (two subgraphs, math-ish labels),
//                a bar, a donut and a two-series line chart, and one broken chart
//   [e2e:visuals-slow]  the same reply streamed slowly, to see the placeholders
//   [e2e:ui]  a reply with a ```ui block: a card, stat tiles, a table, a list
//                and two choices; [e2e:ui-slow] streams it slowly
//   [e2e:picks]  reads two hotel pages this server also serves (one shares a
//                picture, one doesn't), then answers with a row of cards;
//                [e2e:picks-bare] answers with cards for pages it never read
//   [e2e:weekly-mail]  emails a report to sam@acme.example through Gmail
//   [e2e:slow]  counts "part1. part2. ..." to part40, one every 200 ms (8 s),
//                so a test can leave, reload or stop while the reply streams
//   [e2e:stall]  the first time: half an answer, then silence with the line still
//                open; asked again, it answers in full
//   [e2e:step-then-quiet]  runs one command, then waits 6 s before answering
//   [e2e:pause]  waits 2.5 s before its first word, then a one-line answer
//   [e2e:card-settings]  puts a card under its reply to open Settings, Models
//   [e2e:card-connect]   puts a card under its reply to connect Gmail; once the
//                zWork note says the user connected it, answers cardConnected
//   [e2e:find-tools]  with the fake calendar (fake-mcp.mjs) connected: checks its
//                tools start off, calls find_tools, then the tool it switched on
//   [e2e:bad-request]  refuses with a raw provider 400 JSON error, so the
//                test can check the user sees plain words instead
//   [e2e:router-model-gone]  answers like zWork's cloud router when every
//                provider says the model is gone (a 502 wrapping 404s)
//   [e2e:out-of-credit]  says 402 (out of credit) to every model but
//                e2e-spare-model, which answers SPARE_REPLY: the backup model flow
//   "Save what you just did as a skill" (what the Save as a skill button sends):
//                calls save_skill for "e2e-weekly-report", then confirms
//   [e2e:recall]  says whether an earlier turn's bash call and its result
//                came back as real tool messages (history keeps tool work)
//   [e2e:mask]  with a card number in the message: says whether the request
//                carried the real number; when it got a stand-in like
//                [[card-1]] instead, echoes it with bash and names it back
//   [e2e:remember]  only in the background memory call (its prompt ends
//                "MEMORY NOTES START"): notes one preference, MEMORY_NOTE
//   anything else: a short streamed greeting
//
// Usage: node e2e/fake-model.mjs [port]   (prints "fake model on <port>")
import http from "node:http";
import { crc32, deflateSync } from "node:zlib";
import { E2E_SPEC_WIDGET, E2E_WIDGETS } from "./fixtures/widgets.mjs";

// The page's script proves scripts run (it writes the heading), then reports
// what the sandbox lets it reach: the app's page, its storage, the network.
const E2E_PAGE = `<!doctype html>
<html><head><title>Weekly numbers</title></head>
<body style="font-family: sans-serif; margin: 24px">
<h1 id="title">Waiting for the script</h1>
<p>Sales went up 12% this week.</p>
<p id="reach"></p>
<script>
document.getElementById("title").textContent = "Weekly numbers, drawn by a script";
const reach = [];
try { parent.document.title; reach.push("app:open"); } catch { reach.push("app:blocked"); }
try { localStorage.length; reach.push("storage:open"); } catch { reach.push("storage:blocked"); }
fetch(location.href)
  .then(() => reach.push("network:open"), () => reach.push("network:blocked"))
  .then(() => { document.getElementById("reach").textContent = reach.join(" "); });
</script>
</body></html>
`;

const E2E_STYLED_PAGE = `<!doctype html>
<html><head><title>Styled</title><link rel="stylesheet" href="./e2e-style.css"></head>
<body><h1>Styled by a sibling file</h1><div id="box">The border comes from the style sheet.</div></body></html>
`;
const E2E_STYLE = "body { font-family: sans-serif; margin: 24px } h1 { color: rgb(0, 128, 0) } #box { border: 2px dashed rgb(0, 128, 0); padding: 12px }\n";

/** What the memory observer saves for a turn marked [e2e:remember]. */
export const MEMORY_NOTE = "Writes dates day first";

export const REPLIES = {
  hello: "Hello from the test model. Everything is working.",
  widgetsDone: "Your widgets are on Home.",
  toolDone: "The command printed e2e-tool-ok.",
  recalled: "Earlier, the bash command printed e2e-tool-ok.",
  forgot: "I can't see the earlier tool call.",
  maskLeaked: "I can see the card number.",
  maskMissing: "I got no card number at all.",
  fileDone: "I saved `e2e-report.md` with the summary.",
  csvDone: "I saved `e2e-sales.csv` with the numbers.",
  htmlDone: "I saved `e2e-page.html` for you to look at.",
  styledDone: "I saved `e2e-styled.html` with its own style sheet.",
  cardSettingsWhy: "You need a model key for that.",
  cardConnectWhy: "I need Gmail to read your inbox.",
  cardShown: "Press the button when you're ready.",
  cardConnected: "Gmail is connected, so I'll read your inbox now.",
  skillSaved: "Saved it as a skill called e2e-weekly-report.",
  toolsStartedOn: "The calendar tools were already on.",
  toolNotFound: "find_tools did not switch on list_events.",
  calendarRead: "Your day: Standup at 9:00, Design review at 14:00.",
};

/** The [e2e:slow] reply: numbered parts, so a test can spot a gap. */
export const SLOW_PARTS = 40;
const SLOW = Array.from({ length: SLOW_PARTS }, (_, i) => `part${i + 1}.`).join(" ");

/** The message the "Save as a skill" button sends (ChatView.tsx). */
const SAVE_SKILL_ASK = "Save what you just did as a skill";

const LONG = [
  "## Plan",
  "",
  "Here is a longer answer so the chat has to lay out real content.",
  "",
  "- First step with a fairly long line of text that should wrap nicely inside the message column",
  "- Second step",
  "- Third step",
  "",
  "| Item | Owner | Due |",
  "| --- | --- | --- |",
  "| Report | Sam | Friday |",
  "| Invoice | Alex | Monday |",
  "",
  "```js",
  "console.log('e2e code block');",
  "```",
  "",
  "That is the end of the long answer.",
].join("\n");

const VISUALS = [
  "At the bottom of the swing, tension pulls up and weight pulls down. What's left over is the centripetal force.",
  "",
  "```mermaid",
  "flowchart LR",
  "  subgraph forces[Forces on the bob]",
  "    T[Tension T, up]",
  "    W[Weight mg, down]",
  "  end",
  "  subgraph net[What they add up to]",
  "    F[\"F_c = T - mg = mv^2/r\"]",
  "    A[\"$$a_c = \\frac{v^2}{r}$$\"]",
  "  end",
  "  T --> F",
  "  W --> F",
  "  F --> A",
  "```",
  "",
  "Here is where November's money went.",
  "",
  "```chart",
  "{",
  '  "type": "bar",',
  '  "title": "Spending by category, November",',
  '  "x": "category",',
  '  "series": ["amount"],',
  '  "unit": "$",',
  '  "data": [',
  '    {"category": "Rent", "amount": 1450},',
  '    {"category": "Groceries", "amount": 420},',
  '    {"category": "Eating out", "amount": 235},',
  '    {"category": "Transport", "amount": 160},',
  '    {"category": "Utilities", "amount": 120}',
  "  ]",
  "}",
  "```",
  "",
  "```chart",
  '{"type": "donut", "title": "Share of the month", "x": "category", "series": ["amount"], "unit": "$", "data": [{"category": "Rent", "amount": 1450}, {"category": "Groceries", "amount": 420}, {"category": "Eating out", "amount": 235}, {"category": "Transport", "amount": 160}, {"category": "Utilities", "amount": 120}]}',
  "```",
  "",
  "```chart",
  '{"type": "line", "title": "Food over six months", "x": "month", "series": ["groceries", "eatingOut"], "unit": "$", "data": [{"month": "Jun", "groceries": 380, "eatingOut": 310}, {"month": "Jul", "groceries": 395, "eatingOut": 290}, {"month": "Aug", "groceries": 410, "eatingOut": 260}, {"month": "Sep", "groceries": 400, "eatingOut": 250}, {"month": "Oct", "groceries": 430, "eatingOut": 240}, {"month": "Nov", "groceries": 420, "eatingOut": 235}]}',
  "```",
  "",
  "```chart",
  '{"type": "bar", "x": "category", "series": ["amount"], "data": "not a list"}',
  "```",
  "",
  "Rent is most of it; eating out is falling month by month.",
].join("\n");

const UI_REPLY = [
  "Two plans fit what you use.",
  "",
  "```ui",
  '{"type":"stat","label":"You spent","value":"$1,240","note":"this month"}',
  '{"type":"stat","label":"Budget left","value":"$310"}',
  '{"type":"stat","label":"Subscriptions","value":"6"}',
  '{"type":"card","title":"Switch to the yearly plan","text":"Paying yearly saves two months, and you can still cancel any time before it renews."}',
  '{"type":"table","columns":["Plan","Price","Seats"]}',
  '{"type":"row","cells":["Monthly","$19","1"]}',
  '{"type":"row","cells":["Yearly","$190","1"]}',
  '{"type":"item","text":"Streaming music","note":"$11"}',
  '{"type":"item","text":"Cloud storage, the plan with a very long name that wraps on a narrow window","note":"$3"}',
  '{"type":"choice","text":"Keep monthly"}',
  '{"type":"choice","text":"Switch to yearly"}',
  '{"type":"choice","text":"Keep monthly, and move all six subscriptions onto one card so there is a single bill each month"}',
  "```",
  "",
  "Which one should I set up?",
].join("\n");

/** Where this server listens, for the pages below. */
let self = "";

/** A plain picture (PNG, two tones), so a test can see it was loaded. */
function picture() {
  const [w, h] = [320, 240];
  const rows = Buffer.concat(Array.from({ length: h }, (_, y) =>
    Buffer.concat([Buffer.from([0]), Buffer.concat(Array.from({ length: w }, (_, x) => Buffer.from(y > h * 0.62 - Math.abs(x - w / 2) / 4 ? [92, 110, 104] : [196, 206, 205])))])));
  const part = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const [len, crc] = [Buffer.alloc(4), Buffer.alloc(4)];
    len.writeUInt32BE(data.length);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([len, body, crc]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), part("IHDR", head), part("IDAT", deflateSync(rows)), part("IEND", Buffer.alloc(0))]);
}

const hotelPage = (name, extra = "") =>
  `<html><head><title>${name}</title>${extra}</head><body><main><h1>${name}</h1><p>${`${name} is a quiet hotel close to the metro, with a pool and a rooftop bar. `.repeat(6)}</p></main></body></html>`;

/** A row of hotels, as the prompt asks for them. */
const picksReply = (dir = "hotels") => [
  "Five modern hotels, all close to the centre:",
  "",
  "```ui",
  JSON.stringify({ type: "card", title: "The Middle House", url: `${self}/${dir}/middle`, meta: "Jing'an, 4.7 stars, $310", text: "Quiet rooms above the shops, with a large pool.", tags: ["Pool", "Metro 3 min"] }),
  JSON.stringify({ type: "card", title: "Bund Riverside", url: `${self}/${dir}/bund`, meta: "The Bund, 4.4 stars, $180", text: "River views for less." }),
  JSON.stringify({ type: "card", title: "A hotel with a long name that has to wrap onto a second line and then stop", url: `${self}/${dir}/unread`, meta: "Xuhui, 4.5 stars, $205", tags: ["Breakfast included", "Gym", "Late check-out"] }),
  JSON.stringify({ type: "card", title: "Suzhou Creek House", url: `${self}/${dir}/unread-2`, meta: "Hongkou, 4.3 stars, $140" }),
  JSON.stringify({ type: "card", title: "Lane 88", meta: "Huangpu, 4.6 stars, $160", text: "Ask by phone; it has no website." }),
  "```",
  "",
  "Shall I check dates for one of them?",
].join("\n");

const MEETING_NOTE = [
  "# Launch moves to Friday",
  "",
  "## Summary",
  "The team agreed to move the launch to Friday so the deck can be finished first.",
  "",
  "## People",
  "- You",
  "- Others",
  "",
  "## Decisions",
  "- Launch on Friday instead of Wednesday.",
  "",
  "## Action items",
  "- [ ] **Sam:** send the deck, by Wednesday",
].join("\n");

function lastUserText(messages) {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.role !== "user") continue;
    if (typeof m.content === "string") return m.content;
    if (Array.isArray(m.content)) return m.content.map((p) => p.text || "").join(" ");
  }
  return "";
}

function toolResultsSinceLastUser(messages) {
  let n = 0;
  for (let i = messages.length - 1; i >= 0; i--) {
    if (messages[i].role === "user") break;
    if (messages[i].role === "tool") n++;
  }
  return n;
}

function plan(req) {
  const messages = req.messages || [];
  const text = lastUserText(messages);
  const done = toolResultsSinceLastUser(messages) > 0;
  const hasTools = Array.isArray(req.tools) && req.tools.length > 0;
  // The memory observer after a turn (sidecar memory/capture.rs).
  if (text.includes("MEMORY NOTES START")) {
    if (!text.includes("[e2e:remember]")) return { text: '<skip_summary reason="noise" />' };
    return {
      text: `<observation><type>preference</type><title>${MEMORY_NOTE}</title><subtitle>Use dd/mm/yyyy in documents.</subtitle><facts><fact>Asked for day-first dates</fact></facts><concepts><concept>dates</concept></concepts></observation>`,
    };
  }
  // Group chat: answer with the name of the crew member who was asked.
  // A relay: each member answers and @mentions the next one, so a hand-off chain can be tested.
  if (text.includes("[e2e:chain]") || (text.includes("mentioned you in the group chat") && text.includes("baton"))) {
    const all = [...JSON.stringify(req).matchAll(/## You are ([^\\"]+?)(?:\\n|\\\\n)/g)];
    const me = all.length ? all[all.length - 1][1] : "Nobody";
    const next = { "Maxine Ops": "Orla", "Orla Notes": "Pip", "Pip Quick": "Maxine" }[me] || "Maxine";
    return { text: `${me} here. @${next} baton` };
  }
  // A slow reply that starts by naming the next member, to check Stop hands nothing over.
  if (text.includes("[e2e:slowpass]")) return { text: `@Orla baton ${SLOW}`, everyMs: 200 };
  // Group chat look: a reply of three short paragraphs, which the thread shows as three bubbles.
  if (text.includes("[e2e:paras]")) return { text: "First short paragraph.\n\nSecond short paragraph.\n\nThird and last one." };
  // Group chat: a member who copies the "Name:" label others' lines carry, which the thread must not show.
  if (text.includes("[e2e:label]")) {
    const all = [...JSON.stringify(req).matchAll(/## You are ([^\\"]+?)(?:\\n|\\\\n)/g)];
    return { text: `${all.length ? all[all.length - 1][1] : "Nobody"}: labelled hello.` };
  }
  // Group chat: a member who works for a few seconds (a slow command) before answering.
  if (hasTools && text.includes("[e2e:slowtool]")) {
    return done ? { text: "Slow job finished." } : { text: "", tool: { name: "bash", args: { command: "sleep 4; echo e2e-slow-ok" } } };
  }
  if (text.includes("[e2e:who]")) {
    const all = [...JSON.stringify(req).matchAll(/## You are ([^\\"]+?)(?:\\n|\\\\n)/g)];
    return { text: `${all.length ? all[all.length - 1][1] : "Nobody"} here.` };
  }
  if (hasTools && text.includes("[e2e:mask]")) {
    if (JSON.stringify(req).includes("4111 1111 1111 1111")) return { text: REPLIES.maskLeaked };
    const stand = (text.match(/\[\[card-\d+\]\]/) || [])[0];
    if (!stand) return { text: REPLIES.maskMissing };
    return done
      ? { text: `Saved ${stand} for you.` }
      : { text: "Checking it.", tool: { name: "bash", args: { command: `echo ${stand}` } } };
  }
  if (text.includes("[e2e:recall]")) {
    const called = messages.some((m) => m.role === "assistant" && (m.tool_calls || []).some((c) => c.function?.name === "bash"));
    const result = messages.some((m) => m.role === "tool" && JSON.stringify(m.content).includes("e2e-tool-ok"));
    return { text: called && result ? REPLIES.recalled : REPLIES.forgot };
  }
  if (hasTools && text.includes("[e2e:tool]")) {
    return done
      ? { text: REPLIES.toolDone }
      : { text: "Running it now.", tool: { name: "bash", args: { command: "echo e2e-tool-ok" } } };
  }
  // Runs the command the test hands over, then says how it went.
  const run = text.match(/\[e2e:run ([A-Za-z0-9+/=]+)\]/);
  if (hasTools && run) {
    if (!done) return { text: "", tool: { name: "bash", args: { command: Buffer.from(run[1], "base64").toString() } } };
    const last = messages.filter((m) => m.role === "tool").at(-1);
    return { text: /denied|refused|didn't allow|not allowed/i.test(JSON.stringify(last.content)) ? "I left everything as it was." : "All tidied up." };
  }
  if (hasTools && text.includes("[e2e:picks]") && toolResultsSinceLastUser(messages) < 2) {
    return { text: "", tool: { name: "web_fetch", args: { url: `${self}/hotels/${["middle", "bund"][toolResultsSinceLastUser(messages)]}` } } };
  }
  if (text.includes("[e2e:picks")) return { text: picksReply(text.includes("bare") ? "unread" : "hotels") };
  if (hasTools && text.includes("[e2e:weekly-mail]") && toolResultsSinceLastUser(messages) < 2) {
    if (!done) return { text: "", tool: { name: "use_app", args: { app: "Gmail" } } };
    const words = { subject: "Weekly report", body: `Report written at ${Date.now()}.` };
    return { text: "", tool: { name: "composio__GMAIL_SEND_EMAIL", args: { recipient_email: "sam@acme.example", ...words } } };
  }
  if (text.includes("[e2e:weekly-mail]")) return { text: "The weekly report is ready." };
  // A step, then several quiet seconds before the answer.
  if (hasTools && text.includes("[e2e:step-then-quiet]")) {
    return done
      ? { text: REPLIES.toolDone, firstMs: 6000 }
      : { text: "", tool: { name: "bash", args: { command: "echo e2e-tool-ok" } } };
  }
  if (hasTools && text.includes("[e2e:file]")) {
    return done
      ? { text: REPLIES.fileDone }
      : {
          text: "Writing the file.",
          tool: { name: "write", args: { path: "e2e-report.md", content: "# E2E report\n\nAll good.\n" } },
        };
  }
  if (hasTools && text.includes("[e2e:csv]")) {
    const csv = 'Region,Customer,Sales\nNorth,"Acme, Inc.",1200\nSouth,Globex,980\n';
    return done
      ? { text: REPLIES.csvDone }
      : { text: "Writing the table.", tool: { name: "write", args: { path: "e2e-sales.csv", content: csv } } };
  }
  if (hasTools && text.includes("[e2e:html]")) {
    return done
      ? { text: REPLIES.htmlDone }
      : { text: "Writing the page.", tool: { name: "write", args: { path: "e2e-page.html", content: E2E_PAGE } } };
  }
  if (hasTools && text.includes("[e2e:styled-page]")) {
    const n = toolResultsSinceLastUser(messages);
    if (n === 0) return { text: "Writing the style sheet.", tool: { name: "write", args: { path: "e2e-style.css", content: E2E_STYLE } } };
    if (n === 1) return { text: "Writing the page.", tool: { name: "write", args: { path: "e2e-styled.html", content: E2E_STYLED_PAGE } } };
    return { text: REPLIES.styledDone };
  }
  // zWork's own note after a Connect press (cards.rs answer_note): proves the
  // press reached the model as zWork's context, not as something typed.
  if (text.includes("<zwork-context>") && text.includes("The user tapped Connect on your card and connected Gmail")) {
    return { text: REPLIES.cardConnected };
  }
  if (hasTools && text.includes("[e2e:card-settings]")) {
    return done
      ? { text: REPLIES.cardShown }
      : { text: REPLIES.cardSettingsWhy, tool: { name: "show_card", args: { kind: "settings", page: "models" } } };
  }
  if (hasTools && text.includes("[e2e:card-connect]")) {
    return done
      ? { text: REPLIES.cardShown }
      : { text: REPLIES.cardConnectWhy, tool: { name: "show_card", args: { kind: "connect", app: "gmail" } } };
  }
  if (hasTools && text.includes(SAVE_SKILL_ASK)) {
    return done
      ? { text: REPLIES.skillSaved }
      : {
          text: "Saving the steps.",
          tool: {
            name: "save_skill",
            args: {
              name: "e2e-weekly-report",
              description: "Write the weekly report: run the check, then save a short summary.",
              instructions: "1. Run the check.\n2. Save the summary as a report file.",
            },
          },
        };
  }
  if (hasTools && text.includes("[e2e:find-tools]")) {
    const names = req.tools.map((t) => t.function?.name || t.name || "");
    const listEvents = names.find((n) => n.startsWith("mcp__") && n.endsWith("__list_events"));
    const steps = toolResultsSinceLastUser(messages);
    if (steps === 0) {
      return names.some((n) => n.startsWith("mcp__"))
        ? { text: REPLIES.toolsStartedOn }
        : { text: "Looking for the calendar.", tool: { name: "find_tools", args: { query: "list my calendar events" } } };
    }
    if (steps === 1) {
      return listEvents
        ? { text: "Reading it.", tool: { name: listEvents, args: {} } }
        : { text: REPLIES.toolNotFound };
    }
    return { text: REPLIES.calendarRead };
  }
  if (hasTools && text.includes("[e2e:widgets]")) {
    const w = E2E_WIDGETS[toolResultsSinceLastUser(messages)];
    return w ? { text: `Adding ${w.title}.`, tool: { name: "save_widget", args: w } } : { text: REPLIES.widgetsDone };
  }
  // What the "Add to Home" button under a reply sends: one widget, as a spec.
  if (hasTools && text.includes("Add this to my Home as a widget.")) {
    return done ? { text: REPLIES.widgetsDone } : { text: "Adding it.", tool: { name: "save_widget", args: E2E_SPEC_WIDGET } };
  }
  // Meeting notes (sidecar meetings::write_up): the transcript comes in, a note goes out.
  if (text.startsWith("Recorded ") && text.includes("Transcript:")) return { text: MEETING_NOTE };
  if (text.includes("[e2e:long]")) return { text: LONG };
  // A reply big enough to cost real money on a priced model (spend.e2e.ts).
  if (text.includes("[e2e:big-bill]")) return { text: REPLIES.hello, usage: { prompt_tokens: 2_000_000, completion_tokens: 500_000 } };
  // A long tail after the choices, so a test can see them while the reply is still coming.
  if (text.includes("[e2e:ui-slow]")) return { text: `${UI_REPLY}\n\n${"I can also compare the plans line by line. ".repeat(40)}`, everyMs: 30 };
  if (text.includes("[e2e:ui]")) return { text: UI_REPLY };
  if (text.includes("Switch to yearly") && !text.includes("[e2e:")) return { text: "Done: you're on the yearly plan." };
  if (text.includes("[e2e:visuals-slow]")) return { text: VISUALS, everyMs: 25 };
  if (text.includes("[e2e:visuals]")) return { text: VISUALS };
  if (text.includes("[e2e:slow]")) return { text: SLOW, everyMs: 200 };
  // Asked again, the newest message is the engine's "carry on", so look at all of them. Naming the chat (no tools) never stalls.
  if (messages.some((m) => JSON.stringify(m.content ?? "").includes("[e2e:stall]")))
    return !req.tools?.length || stalled++ ? { text: "All of it this time." } : { text: "Only half of", stall: true };
  if (text.includes("[e2e:pause]")) return { text: "Thought it over: yes.", firstMs: 2500 };
  return { text: REPLIES.hello };
}

function chunk(delta, finish = null) {
  return { id: "e2e", object: "chat.completion.chunk", created: 0, model: "e2e-model",
    choices: [{ index: 0, delta, finish_reason: finish }] };
}

let stalled = 0;

async function stream(res, p) {
  res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache", Connection: "close" });
  const send = (obj) => res.write(`data: ${JSON.stringify(obj)}\n\n`);
  send(chunk({ role: "assistant", content: "" }));
  if (p.firstMs) await new Promise((r) => setTimeout(r, p.firstMs));
  // A few words at a time, like a real model (one word at a time when slow).
  const words = p.text.split(/(\s+)/);
  const step = p.everyMs ? 2 : 4;
  for (let i = 0; i < words.length; i += step) {
    if (p.everyMs) {
      await new Promise((r) => setTimeout(r, p.everyMs));
      if (res.destroyed) return; // stopped
    }
    send(chunk({ content: words.slice(i, i + step).join("") }));
  }
  if (p.stall) return; // the line stays open
  if (p.tool) {
    const args = JSON.stringify(p.tool.args);
    send(chunk({ tool_calls: [{ index: 0, id: `call_${Date.now()}`, type: "function",
      function: { name: p.tool.name, arguments: "" } }] }));
    for (let i = 0; i < args.length; i += 24) send(chunk({ tool_calls: [{ index: 0, function: { arguments: args.slice(i, i + 24) } }] }));
    send(chunk({}, "tool_calls"));
  } else {
    send(chunk({}, "stop"));
  }
  send({ id: "e2e", object: "chat.completion.chunk", created: 0, model: "e2e-model", choices: [],
    usage: p.usage
      ? { ...p.usage, total_tokens: p.usage.prompt_tokens + p.usage.completion_tokens }
      : { prompt_tokens: 10, completion_tokens: 10, total_tokens: 20 } });
  res.end("data: [DONE]\n\n");
}

export const SPARE_REPLY = "The spare model picked this one up.";

export function startFakeModel(port = 0) {
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const json = (code, obj) => {
        res.writeHead(code, { "Content-Type": "application/json" });
        res.end(JSON.stringify(obj));
      };
      if (req.url.startsWith("/hotels/")) {
        const page = req.url.slice("/hotels/".length);
        if (page === "middle.png") return void res.writeHead(200, { "Content-Type": "image/png" }).end(picture());
        res.writeHead(200, { "Content-Type": "text/html" });
        return void res.end(page === "middle" ? hotelPage("The Middle House", '<meta property="og:image" content="/hotels/middle.png">') : hotelPage("Bund Riverside"));
      }
      if (req.method === "GET") return json(200, { object: "list", data: [{ id: "e2e-model", object: "model" }] });
      // Where the app sends "Report a problem" and "Report this reply" (its zWork server is this one).
      if (req.url.endsWith("/logs/report")) {
        if (body.includes("[e2e:refuse]")) return json(500, { error: "no" });
        const file = JSON.parse(body).files[0];
        if (file.name === "problem.json") return json(200, { code: JSON.parse(file.text).note ? "ZW-E2EPR2" : "ZW-WRONG2" });
        const { reply } = JSON.parse(file.text);
        return json(200, { code: file.name === "reply-report.json" && reply && !body.includes("my private question") ? "ZW-E2EOK2" : "ZW-WRONG2" });
      }
      if (!req.url.endsWith("/chat/completions")) return json(404, { error: "not here" });
      let parsed = {};
      try { parsed = JSON.parse(body || "{}"); } catch {}
      const p = plan(parsed);
      if (!parsed.stream) {
        // Chat titles get "E2E chat"; the memory observer gets its planned reply.
        const content = lastUserText(parsed.messages || []).includes("MEMORY NOTES START") ? p.text : "E2E chat";
        return json(200, { id: "e2e", object: "chat.completion", choices: [
          { index: 0, message: { role: "assistant", content }, finish_reason: "stop" }],
          usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } });
      }
      if (lastUserText(parsed.messages || []).includes("[e2e:bad-request]")) {
        return json(400, { error: { message: "messages.4: `tool_use` ids were found without `tool_result` blocks",
          type: "invalid_request_error" } });
      }
      if (lastUserText(parsed.messages || []).includes("[e2e:router-model-gone]")) {
        res.writeHead(502, { "content-type": "text/plain" });
        return void res.end("router_upstreams_failed: OpenRouter:z-ai/glm-5.3-flash:floor 404 Not Found "
          + '{"error":{"message":"No endpoints found that support tool use.","code":404}}'
          + " | OpenRouter:deepseek/deepseek-v4-flash 404 Not Found {\"error\":{\"code\":404}}");
      }
      if (lastUserText(parsed.messages || []).includes("[e2e:out-of-credit]")) {
        if (parsed.model !== "e2e-spare-model") {
          return json(402, { error: { message: "This request requires more credits.", type: "insufficient_quota" } });
        }
        return void stream(res, { text: SPARE_REPLY });
      }
      void stream(res, p);
    });
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => {
    self = `http://127.0.0.1:${server.address().port}`;
    resolve(server);
  }));
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const server = await startFakeModel(Number(process.argv[2] || 0));
  console.log(`fake model on ${server.address().port}`);
}
