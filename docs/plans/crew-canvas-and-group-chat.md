# Crew canvas and crew group chat: implementation plan

Status: plan, no code yet. Written 2026-12-07.

Two linked features built on one shared base:

1. **Crew canvas**: an open canvas where crew members sit as nodes in a graph. You can see who is working and on what, who is asleep, and who is waiting on whom. Lines show where information is flowing, and the files they are touching show up next to them.
2. **Crew group chat**: a texting view (the feel of a Discord channel or an Instagram DM) where you chat with one or more crew members. They answer like people: short and casual. A message never sets off every member at once.

Both depend on the same two new pieces: a **presence model** (what each member is doing right now) and **crew-to-crew messaging** (one member asks another and waits). Build those once and both views read from them.

Audience reminder: zWork is for students and professionals with recurring office paperwork, not developers. Every label below is written for them. "Agent", "node", "run", "tool" and "graph" never appear in the UI.

---

## 0. What exists today (read before building)

| Piece | Where | What it gives us |
|---|---|---|
| Crew members | `sidecar-rust/src/crewstore.rs` (`crew.json`) | `CrewMember { id, name, avatar, color, instructions, apps }`. `prompt_block()` adds the member's instructions to the system prompt. `allows_tool()` limits the Composio apps they can use. The built-in Finance member uses the same path. |
| Crew in a chat | `chatstore::Chat.crew_id`, `harness_turn.rs` ~L1896 | A chat with a `crew_id` runs with that member's instructions and app limits. A chat has one member at most. |
| Agent turn | `agent::run_agent_turn(...)` → `harness_turn::run_agent_turn` | One run produces an event stream (`delta`, `tool_use`, `tool_result`, `status`, `done`, `usage`, …). Run caps: `DEFAULT_MAX_TURNS = 80` and `DoomLoopDetector`. |
| Live runs | `agent/run_state.rs` | `register_run`/`live_run(chat_id)` and gates for questions and approvals. Steer, follow-up and next-run queues. This is how we know "working" and "waiting on you". |
| Sub-agents | `harness_turn::spawn_subagent_at_depth` | A durable child session that the parent waits on, with `MAX_SUBAGENT_DEPTH = 1` and `ZWORK_SUBAGENT_MAX_TURNS` (40). It **bills to the parent's run id** (`RouterTag { run_id: parent_run_id }`) and sends `subagent_started`/`subagent_done` events. This is the template for one member asking another. |
| Scheduler | `scheduler.rs`, `schedulestore.rs` | A 60 s tick, a `RUNNING` set to prevent overlapping runs, a free-tier cap of 3 enabled tasks and a 15-minute minimum interval. Each run gets its own `automation` chat with the task's `crew_id`, run id `sched_…`, and its result goes to the inbox. |
| Inbox and notifications | `inboxstore.rs`, the `post_to_inbox` tool | `kind` is summary, flag or error. `pending_action` holds approvals. `notify_channel` sends a notification outside the app. |
| Billing | `trigger_for(run_id)`, router headers `x-zwork-run-id`/`x-zwork-trigger` | The router counts a run's **first** call against quota. Later calls with the same run id are continuations. The run id prefix decides the trigger label (`sched_` → schedule). |
| Avatars | `app/src/components/crew/CrewAvatar.tsx`, the `bot-avatars` package | Avatar states are already `working` / `sleeping` / `default`, taken from `chats[].working` and `scheduledTasks[].running`. |
| Crew page | `app/src/components/crew/CrewPage.tsx` | Built from a `PageShell` and a card grid, and polls schedules every 15 s. |
| Page kit | `app/src/components/page/Page.tsx`, `design.md` | `PageShell`, `ListRow`, `Card`, `Badge`, `Segmented`, `EmptyState`, `useConfirm`, `OverflowMenu`. Status is shown as a text Badge, with no colored dots. |

**Lesson from the current build** (the inbox screenshot that came with this task): `scheduler_loop` calls `note_missed_run` on **every 60 s tick** while an overdue task is still running. `next_run_at` only moves forward when the run finishes, and `run_task` returns early on the `RUNNING` guard *after* the notice has been posted. A 30-minute late run therefore posted about 30 "ran late" items. The general rule for this plan: **every automatic message needs a dedup key and a rate limit enforced in the sidecar, not in a prompt.** That bug is tracked as its own fix and is not part of this plan.

---

## 1. References researched

- **Grok Bot (xAI, "Designing Grok Bot for a world of persistent agents", Sep 2026).** Persistent named Bots, each with an avatar, memory and its own computer. What we take from it:
  - **The avatar is the status indicator.** Bots move through idle → thinking → working → waiting → blocked/needs help → done, and the avatar's motion shows which. There is no separate status light and no "…" typing dots. Hovering shows the current action in words.
  - **One timeline mixes kinds of entries.** Prose, small system events ("Created routine") and cards ("6 messages with Kenny, Tyler and Jenny", an email ready to send) all sit in one transcript.
  - **The user can see a Bot's computer at three depths**: Status (an icon), Preview (a pinned side panel) and Takeover (full screen). Group chats hold at most 6 Bots, and one coordinating Bot can route work to specialists.
  - Sources: [grok.com/news/designing-grok-bot](https://grok.com/news/designing-grok-bot), [ZenML summary](https://www.zenml.io/llmops-database/designing-persistent-multi-agent-workflows-for-grok-bot).
- **Duet (duet.noisyarchitects.org).** A desktop design tool whose agent chat is "a group chat, not a text box". What we take from it:
  - Each member has **its own color, used everywhere**.
  - **You choose who answers**, and `@name` hands a message to the other agent. Only one agent answers each message.
  - A **history strip of rings colored by author** shows who changed what.
  - There are three autonomy levels (Suggest / Ask first / Auto).
  - Sources: [duet.noisyarchitects.org](https://duet.noisyarchitects.org/), [features](https://duet.noisyarchitects.org/features/).
- **DUET Teams (duetteams.com)** is a different product, probably not the one meant. Agents share one room, and there is "no private agent-to-agent channel": every handoff is visible to the user as a linked item. We take that rule: **every message between members is visible to the user.**

If "duet" meant something else, see open question Q1.

---

## 2. Shared base

### 2.1 Presence model (sidecar)

New module `sidecar-rust/src/crew_presence.rs`. It works out each member's state from data we already have and pushes changes to the app.

```rust
pub enum CrewState {
    Idle,                        // nothing running, no schedule
    Sleeping { next_run_at: u64 },   // has an enabled schedule, not running
    Working  { action: String, chat_id: String, since: u64 },
    Waiting  { on: WaitTarget, since: u64 },   // blocked on someone
    NeedsYou { chat_id: String, gate_id: Option<String> }, // question or approval gate open
    Done     { chat_id: String, at: u64 },     // finished in the last 2 min, then decays to Idle/Sleeping
    Error    { chat_id: String, at: u64 },
}
pub enum WaitTarget { Crew(String), User }
pub struct Presence { pub crew_id: String, pub state: CrewState, pub files: Vec<FileTouch> }
pub struct FileTouch { pub path: String, pub verb: &'static str /* reading|writing|made */, pub at: u64 }
```

- **Sources:**
  - **Working:** `run_state::live_run(chat)` for any chat with that `crew_id`, plus `scheduler::running_ids()`.
  - **NeedsYou:** an open gate, from `chat_gates`, or a pending question.
  - **Waiting:** a live `message_crewmate` wait (§2.2).
  - **Sleeping:** an enabled schedule, using `next_run_at`.
- **Action text** comes from the last `tool_use` of the live run, turned into plain words by a fixed table, for example:
  - `composio__GMAIL_*` → "Reading your email"
  - `read` on `x.xlsx` → "Reading Budget.xlsx"
  - `write`/`edit` → "Writing Budget.xlsx"
  - `web_search` → "Looking something up"
  - `browser_*` → "Using the browser"
  - `desktop_*` → "Using your computer"
  - Unknown tools fall back to "Working". The model's own words are never used here, because they are long and can be misleading.
- **Files:**
  - The path argument of `read`/`write`/`edit`/document tools becomes a `FileTouch`, and so do the `files` on `post_to_inbox`.
  - Each member keeps at most the last 6, and entries older than 10 minutes drop off.
  - Only the **file name** is sent to the UI. The full path stays in the sidecar until the user clicks, and then `fileopen.rs` opens it.
- **Transport:**
  - A new SSE endpoint `GET /crew/presence/stream` sends the full snapshot on connect and changes after that.
  - `GET /crew/presence` returns the snapshot alone.
  - The harness already passes events through `project_harness_event`. Add a hook there that updates presence, so no new polling is needed. Once this is in, the Crew page's 15 s schedule poll can go.
- **Frontend:** `useCrewPresence()` in `lib/store.ts`. `CrewAvatar` reads state from it instead of `useCrewState` (the avatar keeps the same API).

### 2.2 One member asks another: `message_crewmate`

This is a new tool, offered only in chats that have a `crew_id` or belong to a group.

```json
{ "name": "message_crewmate",
  "input": { "to": "<crew name or id>", "message": "what you need from them", "wait": true } }
```

How it runs, reusing the sub-agent path rather than building a new loop:

- The handler resolves `to` to a `CrewMember` and refuses if that member doesn't exist, is the caller, or is not linked to the caller (§3.3, "who may ask whom").
- It opens or reuses one hidden **link chat** per pair: `kind = "crew_link"`, `crew_id = to`, `link_from = from`. Every exchange between those two is kept there, so the user can read it and the receiving member has the earlier context.
- It runs the target as a durable child, like `spawn_subagent_durable`, **but with the target's own `prompt_block` and app limits** (`allows_tool`). It does not get the generic sub-agent prompt.
  - The target's tools are those of a normal crew chat, with two changes: its destructive actions go to the user for approval (the same gate as scheduled runs, so `auto_approve = false`), and it gets no `message_crewmate` of its own beyond the hop limit (below).
- **Billing:** the child uses the caller's run id (`RouterTag { run_id: parent_run_id }`), exactly as sub-agents do today. One thing the user started is billed as one thing.
- `wait: true` blocks the caller's tool call until the target finishes, then returns the target's short reply text plus the names of any files it made.
- `wait: false` returns "sent", and the reply shows up later as a queued follow-up on the caller's chat (`run_state::queue_follow_up`). Phase 4 only.
- **Events:** `crew_message_sent {from, to, link_chat_id, summary}` and `crew_message_replied {…}` go to the presence stream and the crew event log (§2.3). The canvas draws its lines from these.

**Loop and cost limits for crew-to-crew messages.** All are enforced in the sidecar, and each refusal goes back to the model as a short tool error:

| Limit | Value | Why |
|---|---|---|
| Hop depth | 2 (You → A → B; B cannot ask C) | Stops chains. Like `MAX_SUBAGENT_DEPTH`. |
| No cycles | Refuse if the target is already in the caller's wait chain (A waits on B, so B may not ask A) | A wait-for graph cycle would deadlock or ping-pong. |
| Messages per run | 3 `message_crewmate` calls per originating run, across all hops | Limits fan-out from a single request. |
| Turn cap per linked run | 25 (env `ZWORK_CREW_LINK_MAX_TURNS`) | Lower than the 40 for sub-agents, because these requests should be narrow. |
| Concurrent crew runs | 3 across the app, with extra ones queued | Keeps CPU and quota predictable. |
| Same request twice | Refuse a near-duplicate message to the same member in the same run (normalized text hash) | Same idea as `DoomLoopDetector`, applied to messages. |

### 2.3 Crew event log

Append-only JSONL at `~/.zwork/crew/events.jsonl`, rotated at 5 MB:

`{ ts, kind, crew_id, other_id?, chat_id, run_id, text?, file? }`

`kind` is one of `run_started | run_finished | message_sent | message_replied | waiting | needs_you | file_touched | group_reply | ping`.

The canvas reads the last 24 h of it to draw recent lines and the timeline in a member's side panel. The group chat does not depend on it, because its own messages are in the chat store.

---

## 3. Crew canvas

### 3.1 What the user sees

- **Placement:** the Crew page header gets a `Segmented` switch, **Members | Canvas**, and the app remembers which was last open. Canvas mode fills the whole main pane edge to edge (no 960 px `PageShell` width), with the page title and the switch in a slim header row.
  - The **name** of the canvas view is open (Q2). This plan calls it "Canvas".
- **Background:** `paper`, with a faint dot grid in `line-soft` at 24 px. You can pan by dragging empty space and zoom with pinch or ⌘-scroll (60–160%). A "Fit" button sits bottom-right.
- **Nodes:**
  - **You** sits on the left or in the middle: your initial in a circle.
  - Each **crew member** is a node with:
    - the `CrewAvatar` at 56 px, which *is* the state (Grok Bot rule): working motion, sleeping, idle, waiting.
    - the name below it (`text-[13px] font-semibold`)
    - one line of status below the name (`text-[12px] text-ink-muted`), for example:
      - "Reading your email"
      - "Writing Budget.xlsx"
      - "Waiting on Penny"
      - "Needs you" (shown as a warning `Badge`)
      - "Asleep · next run 9:00 AM"
      - "Free"
  - No colored dots. The only color on a node is the member's own avatar color, which matches Duet's "one color per member, everywhere".
- **Lines:**
  - A line joins two members when they are linked (§3.3) or have messaged each other in the last 24 h. Every member is linked to You.
  - At rest a line is a `line` hairline, 1 px.
  - While information is moving, the line turns `ink-muted` at 1.5 px and a small dot in the sender's color travels along it toward the receiver: a request goes out, the answer comes back. Each crossing takes about 900 ms. A busy line shows at most 2 dots.
  - **Waiting** is a dashed line from the waiting member to the one they are waiting on, with a small clock icon at the middle. Hovering it shows "Max asked Penny to find last month's invoice · 1 min ago".
  - **Reduced motion** (`prefers-reduced-motion`): no traveling dots. An active line gets a static arrowhead and stays solid.
- **Files:**
  - Up to 3 small `FileChip`s hang below a member's node, each showing the file icon, the name and a verb ("writing").
  - If two members touched the same file in the last 10 minutes, the file becomes a **shared file node** between them, with thin lines to both. This shows a handoff ("Max made Report.docx, Penny is reading it").
  - Chips fade out 10 minutes after the last touch. Clicking a chip opens the file.
- **Hover a member:** a small card with the current action, how long it has been running, the last thing they said (one line) and their files.
- **Click a member:** a right-hand panel, 360 px, `paper-raised`. Grok's "Preview" level.
  - It shows that member's live activity: the current run's steps, rendered with the components the chat view already uses (`ActivityBlocks` / `Message`), plus recent exchanges between members, as rows such as "Asked Penny · 'find last month's invoice' → 'found it, Invoice-Nov.pdf'".
  - Buttons: **Open chat**, **Stop** (calls `request_stop`), **Edit member**.
  - "Takeover" is out of scope; the existing chat view already serves that purpose.
- **Empty or quiet canvas:**
  - With no crew: an `EmptyState` with the sentence "Add a crew member to see them here." and a **New member** button.
  - With crew but nothing happening: everyone shows Free or Asleep, which is fine as it is. No extra illustration.

### 3.2 Look and feel

- Nodes have no box by default: avatar and text sit straight on the canvas, as in Grok's roster. The selected node gets a `rounded-2xl border-line bg-paper-raised` halo.
- Motion:
  - Lines and chips fade over 140 ms ease.
  - Dots travel on `ease-in-out`.
  - Nodes never bounce (`docs/DESIGN.md` says "No bouncing").
  - Dragging a node follows the pointer exactly. On release it settles with a short spring and no overshoot.
- **Layout:**
  - The first time, You sits in the middle and members go around on a circle, ordered by how often they talk to each other, so linked members end up next to each other.
  - After that, positions are wherever the user drags them, saved per member as `canvas_x`/`canvas_y`, two new optional fields in `crew.json`.
  - New members are placed in the largest empty arc.
- **Rendering:** HTML nodes, absolutely positioned inside a `transform: translate/scale` layer, over one SVG layer for the lines. With at most about 12 nodes, no graph library is needed. A library is a question only if Phase 5 grows into free-form boards (Q3).

### 3.3 Links: who may ask whom

- By default, any member may ask any other member (simplest), but only within the limits in §2.2.
- Phase 5: the user drags from one member to another to **link** them, and clicking a line offers **Unlink**. Once the user has made at least one link by hand, only linked pairs may message each other, and `message_crewmate` refuses unlinked pairs with "You can't reach Penny; ask the user to link you on the canvas."
- Stored in `crew.json` as `CrewMember.links: Vec<String>` (crew ids), symmetric.

### 3.4 Data model changes (canvas)

- `CrewMember` gains `canvas_x: Option<f32>`, `canvas_y: Option<f32>` and `links: Vec<String>`, all `#[serde(default)]`.
- `Chat` gains `link_from: Option<String>` for `kind = "crew_link"` chats. These are hidden from the sidebar, like `automation` chats, and the member's panel can open them.
- New: `crew_presence.rs`, `crew/events.jsonl`, the `message_crewmate` tool, and `GET /crew/presence[/stream]`.

---

## 4. Crew group chat

### 4.1 What the user sees

- **Placement:**
  - A new sidebar entry, **Messages**, under Crew with a `MessageCircle` icon. It shows an unread count, the same way Inbox does.
  - The page has two columns, plus an optional third.
  - **Left column (260 px):** conversations. Group chats show stacked avatars of 2–3 members. One-to-one chats show a single member. Each row has the name, the last line ("Penny: alr found it") and the time. Unread rows show their name in semibold (no colored dot). A **New group** button sits at the top.
  - **Middle column:** the thread.
  - **Right column (collapsible, 260 px):** members, each with avatar, name and the same status line as the canvas ("Writing Budget.xlsx", "Asleep"). Below them, the **files** shared in this chat.
  - A one-to-one "text" with a member is a group with one member, which keeps the model to one shape.
- **Thread:**
  - **Your messages** sit on the right: `bg-ink text-paper`, rounded 18 px, with a tail corner of 6 px.
  - **Members' messages** sit on the left: avatar (28 px), name in `text-[12px] font-semibold` in their color, and a bubble in `bg-paper-raised text-ink`.
  - Back-to-back messages from the same member stack with no repeated avatar, as in Instagram.
  - **Typing:** no "…" dots (Grok rule). The member's avatar in the composer bar switches to its working motion, with the caption "Max is typing" or, during real work, "Max is checking your email". The second form comes from presence.
  - **Read receipts:** under your last message, small faint avatars of whoever has read it ("Seen by Max, Penny"). This is how the user sees that someone read the message and chose not to reply, which is the real-life feel and also makes the router visible.
  - **Work results** arrive as a short text plus a **card**, never a wall of text:
    - a file card for anything it made (opens the file)
    - an approval card for anything it wants to send, reusing the approval UI from the inbox
    - an expandable "what I did" card linking to the full transcript in the member's backstage chat (§4.3)
  - **Pings** (a member reaching out to the user) appear as a normal message with a faint `warning` bar on the left, plus a desktop notification (§4.6).
- **Composer:** the existing `ChatInput`, with an `@` menu listing the members (the same pattern as the slash menu). `@everyone` exists but is capped (§4.4).
- **Header buttons:**
  - **Quiet**: pauses every member in this chat. Nothing new starts, and anything running finishes.
  - **Members**: add or remove members (max 6, as in Grok Bot).
  - An overflow menu with **Rename** and **Delete** (`useConfirm`).

**Voice.** Example from the brief:

> You: yo
> Max: whats up
> You: can you check my email rq
> Max: yeah gotchu, gimme a sec
> *(Max's avatar: working · "Reading your email")*
> Max: alr i saw you have a payment due soon and a meeting later today. anything up with that?
> *[card: 2 things worth a look: Electric bill $84 due Fri · Standup 3:00 PM]*

### 4.2 Data model

Group chats are ordinary chats in `chatstore` with `kind = "group"`, so search, rename, delete, fork and usage totals keep working. Additions:

```rust
// Chat
pub members: Vec<String>,            // crew ids, 1..=6 (kind == "group")
pub quiet: bool,
pub round: Option<RoundState>,       // the open round (§4.4); None when idle
// ChatMessage
pub author: Option<String>,          // None = user, Some(crew_id), Some("system")
pub read_by: Vec<String>,            // crew ids that have read up to this message
pub cards: Vec<Value>,               // file / approval / what-I-did cards
pub ping: bool,
```

**Backstage chats.**
- Each `(group, member)` pair has one hidden chat: `kind = "group_member"`, `parent_chat_id = group`, `crew_id = member`.
- The member's real work runs there, with full tool traces, approvals and compaction. The group chat stores only what the member *said*.
- This keeps the group thread clean and gives each member its own working memory.
- It costs nothing when idle, because a backstage chat is only touched when its member is picked to read or work.

### 4.3 How a reply is produced (agent loop mapping)

Every member turn has two steps. The first is cheap and always runs. The second is expensive and runs only when needed.

1. **Text step (cheap; no tools; the router's flash route or the user's cheapest configured model).**
   - **Input:**
     - the member's `prompt_block`
     - a short **texting style note** (§4.5)
     - the last 20 group messages, or about 3k tokens, as *data* (in the `extra_data` channel, so quoted text can't instruct the model)
     - a 1-line summary of anything older
     - the member's presence
   - **Output** is strict JSON, with at most 2 short messages, no markdown:
     `{ "say": ["yeah gotchu, gimme a sec"], "work": "check the user's inbox for anything due or needing a reply today" | null, "pass": false }`
   - `pass: true` means "read it, nothing to add". The member shows up in read receipts and says nothing.
2. **Work step (only if `work` is set).**
   - It calls `run_agent_turn` on the member's backstage chat, with `work` as the user message and the group's last few messages as `extra_data`. All tools are available, limited by the member's apps. The default `auto_approve = false` applies to anything that sends or posts.
   - While it runs, presence shows the action in the members column and on the avatar.
   - When it finishes, a **second text step** turns the run's final text into 1–2 short messages plus cards. The files come from presence `FileTouch` "made" entries and `post_to_inbox` files; the approvals come from open gates.

This maps onto existing code as follows:
- `run_agent_turn` needs no changes beyond one new trigger value. Text steps go through a small new helper, `harness_turn::complete_once(model, system, data, max_tokens)`: a single provider call with no tools and no session. Such a helper may already exist for titling; if so, reuse it.
- **Run ids:** `grp_<round_id>` for every call in a round. Text steps and work steps share it, the same way sub-agents share their parent's id. Add `"grp_" → "group"` to `trigger_for` so analytics can tell group traffic apart. The billing consequence is open question Q5.

### 4.4 Who reads it first: the router (no fan-out)

Real-life model: you text a group, one or two people see it soon, others later or never. **The router is deterministic code in the sidecar, not an LLM call.** New module `sidecar-rust/src/group_router.rs`.

When the user sends a message:

1. **If the message @-mentions members:** only those members read it, at most 3 (`@everyone` counts as all, capped at 3, picked by score). Mentioned members always produce a text step.
2. **Otherwise**, score each member:
   - **relevance:** keyword overlap between the message and the member's instructions and app names, e.g. "email" ↔ a member with `gmail`. A cheap stemmed bag of words, no embeddings in v1.
   - **conversation:** +big if the user is replying to that member's last message or this continues their exchange; +some if the member spoke in the last 5 messages.
   - **availability:** −some if the member is busy working (they "see it later").
   - **jitter:** small random noise, so the same person doesn't always answer chit-chat like "yo".
3. **Primary reader:** the top score. It reads after 1–3 s (feels human; also batches quick follow-up texts from the user into one turn, see below). It always runs the text step.
4. **Second reader:** the runner-up reads too **only if** its score is close to the top (within a margin) *or* a coin flip at p = 0.3 succeeds. It reads 15–60 s later, **after** the primary's reply, which it sees, and its text step is allowed to `pass`. Most of the time it passes and just shows in "Seen by".
5. **Everyone else:** does not read now and costs nothing. They catch up only when they are next picked, and then they get the 1-line summary of what they missed.

**Batching:** messages the user sends within 4 s of each other are one turn ("yo" + "can you check my email rq" → one text step). The current lane already supports queued follow-ups; the router waits out the 4 s debounce before it opens a round.

**Rounds and the floor.** Every user message (after batching) opens a **round**. A round has a budget, and when the budget is spent, members cannot speak until the user writes again:

| Per round | Cap |
|---|---|
| Members who read | 2 (3 when the user @-mentions 3) |
| Member messages posted | 4 |
| Work steps | 2 |
| Member → member @-handoffs | 1 (counts toward the hop depth in §2.2) |
| Total wall time | 10 min, after which unfinished work reports "still on it, I'll ping you" and moves to the background |

**Messages from members never start a round.** A member's text only reaches another member if it explicitly @-mentions them (a handoff) and the round has a handoff left. The receiving member then gets one text step and may do one work step from the same round budget. That handoff is the only path from member to member, and it is capped at 1.

**Worst case per user message**, with every limit applied:
- 2 readers × (1 text step) + 1 handoff × (1 text step) + 2 work steps × (≤ 80 turns, usually 3–10) + 2 summary text steps.
- That is a fixed constant, not a function of group size. Compare a naive fan-out: N members × N replies × … with no bound.

**Caps across rounds** (sidecar, per group):

| Cap | Value |
|---|---|
| Member messages per hour | 20 |
| Work steps per hour | 6 |
| Pings to the user per day | 3 per member, 6 per group |
| Back-and-forth between members without the user | 2 messages, then the round freezes and the floor returns to the user |
| Same text twice | A member can't post a near-duplicate of its own last 5 messages |

When a cap is hit, the chat shows a quiet system line, e.g. "Penny's taking a break, she's sent a lot this hour", and the members column shows it too. No error dialogs.

### 4.5 Texting style

A style note added to the text step's system prompt (only there; work steps keep the normal prompt so the work quality doesn't change):

- Text like a person in a group chat: 1–2 short messages, usually under 15 words each. Lowercase is fine. No markdown, lists or headers. No "Certainly!" or "Great question".
- Match the user's register: if they write formally, write formally. Mirror their energy and don't over-slang.
- Say you're on it before long work ("gimme a sec"); never pretend you did something you didn't.
- Anything long (a list of 6 emails, a table) goes in a card, and you text only the gist.
- When you have nothing to add, pass.

A per-member **Texting style** setting in the crew editor: *Casual* (default) / *Plain* / *Formal*. The default value is open question Q6.

### 4.6 Members reaching out: pings and calls

- **New tool `ping_user { text }`**, only in group backstage runs and scheduled runs that are attached to a group:
  - posts the text into the group as that member, with `ping: true`
  - fires a desktop notification ("Max: alr i saw you have a payment due soon…") using the existing notification path that `post_to_inbox` uses (`notify_channel`)
  - is rate limited by the per-day ping caps (§4.4) and deduplicated per day by a normalized text hash. The scheduler bug above is the reason the dedup is not optional.
- **Scheduled tasks posting into a group:**
  - `ScheduledTask` gains `group_id: Option<String>`.
  - When it is set, `scheduler::run_task` posts the result into the group instead of the inbox. It runs the result text through a text step, as the task's `crew_id`, so it reads like a text.
  - Flags and errors still go to the inbox as well, so nothing the user must act on is only in a chat.
  - This is the "alr i saw you have a payment due soon…" example, and it needs no new run kind.
- **"Call":** later, together with voice mode (`docs/VOICE_MODE_SPEC.md`). For now a ping is the call. Q7.
- **User pings a member:** `@name` in the composer (§4.4, rule 1).

### 4.7 Phase-later sketch: several zWork users plus crew in one group

Not designed here, just the shape so the earlier phases don't block it:

- **Relay:** groups with more than one human need a shared relay on the zWork API (WebSocket rooms, message persistence, membership, invites by link). The desktop sidecar subscribes to its rooms.
- **Where members run:** each person's crew members **run on that person's machine**, with their apps, files and quota. The relay only carries text and cards. Nobody's agent runs with another person's credentials.
- **Routing:** the router becomes room-level and moves to the relay. It picks which person's member reads, then that member's own sidecar executes. Round budgets are per room and per owner, so one person's crew can't spend another person's quota.
- **Privacy:**
  - What a member texts into a shared room can quote its owner's email or files.
  - Before the first message from a member into a shared room, the owner sets what that member may share (Q8).
  - Approval cards are only shown to the owner.
- **Presence across machines:** only state and action text are shared ("Working · Reading email"). File names are shared only when posted as cards.

---

## 5. Phases (smallest useful slice first)

The group chat is useful sooner: it works even before members can talk to each other. A canvas with nothing flowing on it is just a roster, so the canvas waits until presence exists and then grows as crew messaging arrives.

| Phase | What ships | Main files |
|---|---|---|
| **0. Presence** | `crew_presence.rs` + SSE, the plain-words action table, `CrewAvatar` reads presence, members show a status line on the existing Crew cards. (Useful alone: you can see what scheduled runs are doing.) | `crew_presence.rs`, `run_state.rs` hook, `server.rs`, `lib/store.ts`, `CrewAvatar.tsx`, `CrewPage.tsx` |
| **1. Group chat, smallest slice** | Messages page; groups of 1–4 members; router picks **exactly one** reader (mention or score); text step + optional work step in a backstage chat; round caps; hourly caps; Quiet; read receipts. No second reader, no handoffs, no pings. | `group_router.rs`, `chatstore.rs` (fields, kinds), `harness_turn::complete_once`, `trigger_for`, new `components/messages/*`, Sidebar |
| **2. Feels alive** | Second reader with pass; 4 s batching; cards (file / approval / what-I-did); scheduled task → group (`group_id`); `ping_user` + notifications + dedup; texting-style setting | `scheduler.rs`, `schedulestore.rs`, `tools/mod.rs`, `CrewEditor.tsx`, `ScheduleModal.tsx` |
| **3. Canvas, read only** | Canvas view on the Crew page: nodes, status lines, You-links, file chips, side panel with live steps, Stop | `components/crew/CrewCanvas.tsx`, `crew/events.jsonl` |
| **4. Crew asks crew** | `message_crewmate` (wait only), link chats, all §2.2 limits; canvas lines animate with flow and waiting; group @-handoff between members (1 per round) | `tools/mod.rs`, `harness_turn.rs` (reuse durable child), `crew_presence.rs`, canvas |
| **5. Canvas editing** | Drag to place, drag to link and unlink (links become permissions), shared-file nodes, `wait: false` follow-ups | `crewstore.rs`, canvas |
| **6. Multiplayer (later)** | §4.7: relay, invites, per-owner execution and budgets | zWork API + sidecar client |

**Done for Phase 1:**
- A 4-member group gets 30 casual messages and produces at most 1 member reply per user message. Each @-mention gets an answer from the person mentioned.
- A two-member scripted "agents keep @-ing each other" attempt stops at the caps.
- Tests:
  - `group_router` scoring, batching and caps get unit tests in the style of `DoomLoopDetector`'s.
  - A scratch-`ZWORK_HOME` smoke test with the sidecar on port 8788 counts the router-tagged calls per user message.

---

## 6. Cost: what a user message costs

Rough per-message estimates for Phase 2 (flash route for text steps):

| Kind of message | Calls | Rough tokens |
|---|---|---|
| Chit-chat ("yo") | 1 text step (+ 30% chance of a 2nd reader that passes) | ~3k in / 40 out, ×1.3 |
| Asks for work ("check my email rq") | 1 text step + 1 work run (3–10 turns) + 1 summary text step | similar to one normal zWork chat turn, + ~6k for the two text steps |
| With one member-to-member handoff | + 1 text step + ≤ 1 work run | ≤ 2× the above, hard-capped |

Compare a naive fan-out with 5 members: at least 5 replies per message, and unbounded once replies trigger replies. The caps make the cost of a group message **independent of group size**.

---

## 7. Open questions

1. **Q1 "duet":** I read it as the Duet design app: per-member colors, "you choose who answers", `@` hand-off. If you meant DUET Teams or another product, which one, and what about it did you like?
2. **Q2 Names:** what should the views be called? Canvas is "Canvas" (or "Map", "Floor", "Studio"); group chat is "Messages" (or "Chats", "Crew chat"). It should be words non-technical users already use.
3. **Q3 Canvas scope:** is it only a live map of the crew (this plan), or should it also become a board you arrange work on (sticky notes, files you drop in for a member to pick up)? The second is a larger build and probably needs a canvas library.
4. **Q4 Default links:** may every member ask every other member by default (this plan, with caps), or should crew-to-crew messages be off until you draw a link?
5. **Q5 Billing:** this plan bills a whole round (every member's reply and work for one of your messages) as **one** message under one run id, the same way sub-agents bill today. That is simple and predictable for the user, but generous on the $12 plan if work runs are long. Alternative: one message per work step. Which do you want, and does the router enforce token limits too, or only message counts?
6. **Q6 Texting tone default:** should the default be *Casual* ("yeah gotchu") or *Plain* ("On it, give me a sec"), given professional users? The plan mirrors the user's register in both cases.
7. **Q7 Calls:** does "call" mean a notification ping, which this plan covers, or an actual voice call tied to voice mode?
8. **Q8 Multiplayer privacy:** in a shared room, may your members quote your email or files to other people by default, or only after you approve each message?
9. **Q9 Second reader:** is 30% the right "another person also chimes in" rate? It is cheap, but it is the main knob between "alive" and "noisy".
10. **Q10 Where 1:1 texts live:** should texting with one member replace the existing crew chat ("Chat with Max" on the Crew page opens a text thread), or live alongside it as a different style?
