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
