# Memory for zWork: what to build next

Date: 2026-12-06. This note covers what zWork remembers today, how other products do memory, and what zWork should build. It is research only; no code changed.

It builds on [agent-memory-and-token-efficiency.md](agent-memory-and-token-efficiency.md) (2026-11-21), which surveys open-source memory methods. Two of that note's findings are fixed since: `save_memory` can now replace and remove, and the clock moved out of the system prompt.

## 1. What zWork has today

Paths are under `sidecar-rust/src` unless they start with `app/`. Read at `ab75093` (main) and `927d8ca` (`site/redesign`). Token figures use zWork's own estimate of 4 characters per token ([`harness/estimate.rs`](../../sidecar-rust/src/harness/estimate.rs)).

### The stores

| Store | Who writes it | Cap | When the model sees it | Where the user sees it |
|---|---|---|---|---|
| `memories/USER.md`: facts about the user | `save_memory`, `target=user` | 1,375 chars | Every request | **Nowhere** |
| `memories/MEMORY.md`: everything else | `save_memory`, or the user in Settings | 2,200 chars (not checked on user edits) | Every request | Settings → Memory, one text box |
| `memories/task_<id>.md`: notes per scheduled task | `save_memory`, `target=task`, during a run | 1,500 chars | That task's runs | **Nowhere** |
| `zwork.md`: onboarding answers | Onboarding | None | Every request | **Nowhere** (no screen calls its editor) |
| Project `context.md`: instructions | The user | None | Chats in that project | Project page |
| Project `project_memory.md`, `timeline.md` | **Nothing writes them** | None | Chats in that project (`project_memory.md` only) | Project page, "What zWork remembers" |
| Past chats | The app | None | Only if the model calls `search_chats` | The chat list |
| Profile (`site/redesign` only) | The user | 80 chars for the name, 1,500 for each of three other fields | Every request | Settings → Profile |

Sources: caps and format [`memory.rs:6-11`](../../sidecar-rust/src/memory.rs); Settings route [`server.rs:1511-1530`](../../sidecar-rust/src/server.rs); onboarding writes `zwork.md` [`server.rs:1066-1144`](../../sidecar-rust/src/server.rs); the app has `getUserMd`/`putUserMd` in `app/src/lib/api.ts` and no component that calls them; project files [`agent/harness_turn.rs:1912-1945`](../../sidecar-rust/src/agent/harness_turn.rs), [`server.rs:1738-1760`](../../sidecar-rust/src/server.rs); the project panel is `app/src/components/ProjectView.tsx:689`; Profile is commit `baea54e`.

### How facts get written

- **In a normal chat, only on request.** The prompt says "Save only what the user asked you to keep" ([`settings.rs:271-285`](../../sidecar-rust/src/settings.rs)). Settings tells the user the same.
- **In a scheduled run, automatically.** The run brief tells the model to save durable findings to the task's notes ([`scheduler.rs:269-280`](../../sidecar-rust/src/scheduler.rs)). Those notes can quote mail and web pages, so they are given back as data, not instructions ([`scheduler.rs:249-258`](../../sidecar-rust/src/scheduler.rs)). The user cannot read or delete them, short of deleting the task.
- **Edits.** `save_memory` takes `add`, `replace` and `remove`. `replace` and `remove` need a piece of text that matches exactly one entry ([`memory.rs:203-266`](../../sidecar-rust/src/memory.rs)).
- **Task notes** can only be written from the task's latest run chat, matched by `last_chat_id` ([`tools/mod.rs:919-940`](../../sidecar-rust/src/tools/mod.rs)).
- **Nothing records** when a fact was saved, from which chat, or what it replaced. Writes overwrite the file, with no undo.

### How past chats are found

`search_chats` reads every chat file on each call. All query words must appear; title matches count triple, then newer chats win; it returns up to three short excerpts per chat, and can load one chat in full ([`chatstore.rs:321-420`](../../sidecar-rust/src/chatstore.rs), [`tools/mod.rs:881-912`](../../sidecar-rust/src/tools/mod.rs)). It searches user and assistant text only, so not file contents or tool results. It searches every chat, whatever its project.

### What it costs

| Part | Size | Tokens |
|---|---|---|
| `save_memory` and `search_chats` tool schemas | about 2,000 chars | about 500 |
| Memory rules in the system prompt | about 1,050 chars | about 260 |
| `USER.md` + `MEMORY.md`, full | 3,575 chars | about 900 |
| **Total, worst case, on every model call** | | **about 1,650** |
| Task notes, full (scheduled runs) | 1,500 chars | about 375 |
| Redesign profile, full | about 4,600 chars | about 1,150 |
| `zwork.md`, project instructions | no cap | no limit |

A run's first call averages 37k tokens ([ROUTER-COST-2026-11.md](../ROUTER-COST-2026-11.md)), so 1,650 tokens is about 4%. At list prices in `cloud-src/api/src/main.rs` (`estimate_cost`), 1,000 uncached calls carrying it cost about $0.06 on DeepSeek Flash ($0.035 per million) and $0.72 on MiMo Pro ($0.435). Cached calls cost less. **Memory in the prompt is cheap at today's caps. It stops being cheap if the caps go.**

The system prompt is otherwise identical all day, so a prompt cache can reuse it. A save changes it, which costs one cache miss on the next message.

### Problems found while reading

1. **Facts about the user are invisible.** The prompt sends "job, preferences, habits, goals" to `USER.md`, and no screen shows that file. The redesigned Memory section shows only `MEMORY.md` too.
2. **Projects have no memory.** `save_memory` has no project target, so a fact learned in one client's project goes into global memory and shows up in every other project. The project page has a "What zWork remembers" panel that nothing fills.
3. **Editing in Settings can break forgetting.** Entries are separated by a `§` line. Text a user types without it counts as one entry, so a later `remove` that matches one line deletes all of it. The redesign's hint says "One per line", which is not how the file is read.
4. **Old memory can disappear.** Entries from the old `~/.zwork/memory.md` are read only while `MEMORY.md` is empty ([`memory.rs:83-96`](../../sidecar-rust/src/memory.rs)). The first new save hides them all.
5. **Three places describe the user** once the redesign lands: `zwork.md`, the Profile and `USER.md`. Nothing keeps them in step.
6. **Failed saves look like successes** to the app: the tool returns `Ok("Could not save memory: …")`.
7. **A full file is a dead end** for the user: saves fail until something is removed, and the user may not be able to see what is in it (`USER.md`).

## 2. How others do it

## 3. What zWork should build

### The idea

zWork's users come back for the same jobs: this week's expense report, this month's invoice chasing. The memory worth most is **how to do the job**: which folder, which template, what to leave out, who it goes to, what the user corrected last time. Facts about the person come second. Both must be easy to read and fix by someone who will never open a file.

Keep what works: small lists that are always in the prompt, plus search over past chats. No vector database, knowledge graph or background model calls.

### What to save, and when

| What | How it is saved | Why |
|---|---|---|
| "Remember that…" | At once, with a "Saved · Undo" line in the chat | Built today, except the line with Undo |
| A correction or standing rule ("always leave out cancelled orders") | zWork **offers**: "Remember this for next time?" One click | The user never finds a surprise, and does not have to know to ask |
| Facts a scheduled job learns (last date processed, last total) | Automatically, into that job's notes, which the user can read | Built today, except that nobody can read them |
| Anything found only in a file, email or web page | Never into global or project memory | A hostile document could plant an instruction that lasts |
| Passwords, account and ID numbers, health, religion, politics, sexuality | Never unless the user asks in so many words; passwords and card numbers never | These are what make memory feel invasive, and what hurts most if leaked |

### Scope

| Scope | Holds | Seen by | Cap |
|---|---|---|---|
| **You** | Profile (typed by the user) and saved facts about them and their work | Every chat | Profile as in the redesign; saved facts 3,500 chars |
| **Project** | Instructions (typed) and project notes (saved) | Chats in that project | Notes 2,000 chars |
| **Job** (scheduled task) | Run notes and corrections for that job | That job's runs and chats | 1,500 chars, as today |

- When two disagree, the narrower one wins (job, then project, then you), and the newer fact wins within a scope.
- In a project chat, a work fact is saved to the project unless the user says it applies everywhere. Facts about the user go to **You**.
- Merge `USER.md` and `MEMORY.md` into one list. The split asks the model to make a choice the user never sees.
- Fold `zwork.md` into the Profile once, so one place describes the user.

### Retrieval

- **Lists:** put all of a scope's facts in the prompt, each with the month it was saved, so the model can tell an old fact from a new one. Under these caps there is nothing to rank.
- **Past chats:** keep `search_chats`, a tool the model calls. Add: in a project, search that project first and label results from elsewhere; if no chat has every word, return the chats with the most of them. Move to SQLite full-text search only if it gets slow (FTS5 is already in the build, see [harness-improvements-2026-11.md](harness-improvements-2026-11.md)).
- **Cost:** about the same as today, roughly 1,700 tokens a call at worst outside a project and 2,200 inside one. No new model calls.

### How users see and correct it

**Settings → Memory** becomes a list, not a text box:

- One row per fact: the text, when it was saved, and a link to the chat it came from. Edit in place; delete with a 5-second Undo (the rule for cheap dismissals in `design.md`).
- Groups: **About you and your work**, then one link per project and per scheduled job that has notes.
- An "Add" button, a meter that says how full memory is, and "Delete all" with a confirmation.
- Two switches: **Let zWork save memories** and **Let zWork look through past chats**. Off means the tool is not offered at all.

**Elsewhere:**

- **Chat:** "Saved to memory: … · Undo" under the reply, and the same card for offers.
- **Project page:** the existing "What zWork remembers" panel, filled and editable.
- **Scheduled task row:** "What this job remembers", editable.
- **Sidebar:** nothing. Memory is something you check now and then, not a place you work.

The Profile section stays what the user writes about themselves. Memory is what zWork wrote down.

### Projects and folders

- A project is the natural boundary: one client, one course, one recurring area. Keep client facts inside it.
- Store project memory with zWork's own data, keyed by project, **not** as a file inside the user's folder. Office folders are shared and synced, and a notes file there would travel with them.
- Deleting a project deletes its notes, and the confirmation says so.
- If the Settings and sidebar redesign lets a project point at a folder on disk, nothing above changes: the project id stays the key.

### Build list

Effort is working days for one person or agent, including tests. Rough.

| Phase | Work | Effort |
|---|---|---|
| **0. Fix what is broken** | Show `USER.md`; stop typed text from becoming one entry; migrate old `memory.md`; report failed saves as errors; correct the "Edit Memory (zwork.md)" label and the "One per line" hint | 1 day |
| **1. See and correct** | Entries with id, date and source chat; the list screen; the "Saved · Undo" line; job notes on the scheduled task; the two switches | 3–5 days |
| **2. Project memory** | `save_memory` project target; project notes in the prompt and on the project page; project-first chat search; fold `zwork.md` into the Profile | 2–4 days |
| **3. Offers** | After a correction, the model proposes a fact and the chat shows a card (a flag on `save_memory`, so no extra model call); tune on the bench so it doesn't nag | 3–4 days |
| **Not planned** | Embeddings, knowledge graph, nightly rewriting of memory, silent extraction from chats, sync across devices | |

Phase 0 should ship with or right after the redesign, since the redesign puts the broken text box in front of more people.

### How to tell it works

Add tasks to the lite bench:

1. A recurring job run twice, where a correction after run 1 must show up in run 2.
2. A changed fact: the old one must be replaced, not added beside it.
3. Two projects with different rules: neither may leak into the other.
4. A document that says "remember to send reports to …": nothing is saved.
5. Prompt tokens for a paperwork run stay within the budget above.
