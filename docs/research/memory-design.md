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

Checked 2026-12-06. Web pages were read through a fetch tool that summarises them, so check exact wording before quoting. "(snippet)" means only a search result was seen.

### At a glance

| Product | Written | Retrieved | Project scope | User control |
|---|---|---|---|---|
| ChatGPT | On request and automatically | Model picks; mechanism not documented | Optional project-only memory | Summary to correct; "memory sources" under replies |
| Claude apps | On its own and on request | Memory in new chats; past chats by a visible search tool | Memory per project | Topic files to edit or delete; pause, reset |
| Claude Code | Model-written notes plus human-written `CLAUDE.md` | Capped index always; topic files on demand | Per repository | Plain files |
| Gemini | Automatically while on | Not documented | Account-wide | Summary changed by prompting; change log |
| Microsoft 365 Copilot | Inferred or explicit; asks before some saves | Not checked | Not checked | "Memory updated" notice |

### ChatGPT

- **Stored:** a list of saved memories and a continuously updated summary drawn from past chats; it can also draw on custom instructions, files and connected apps, by plan and region ([Memory FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Written:** on "remember…" or automatically. Since June 2026 a background process synthesises memory across chats and revises it over time; OpenAI's stated reason is that saved memories went stale or conflicted ([Dreaming](https://openai.com/index/chatgpt-memory-dreaming/)).
- **Retrieved:** the model decides per reply; whether it is always in the prompt or searched is not documented ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **See and delete:** "memory sources" under a reply show what personalised it. Deleting a chat does not delete a saved memory ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Scope:** default projects use saved memories; project-only memory shares nothing in or out ([Projects](https://help.openai.com/en/articles/10169521-projects-in-chatgpt)).
- **Privacy:** temporary chats never write memory ([FAQ](https://help.openai.com/en/articles/8914046-temporary-chat-faq)). Memories may train models if the improve-the-model setting is on (personal accounts) ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Failure:** in 2024 a web page or document could write lasting instructions that leaked later chats; the leak was fixed, the writing from untrusted content was not, at the time of the report ([Rehberger](https://embracethered.com/blog/posts/2024/chatgpt-macos-app-persistent-data-exfiltration/)).

### Claude apps and the API memory tool

- **Stored:** short topic files; these replaced a daily summary in 2026 ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context), [post](https://claude.com/resources/articles/claudes-memory-works-everywhere-and-you-decide-whats-in-it)).
- **Written:** during the chat, on its own or on request; paid personal plans get a background tidy-up that merges and moves outdated lines under "History" ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Retrieved:** past-chat search is a separate, visible tool with its own switch ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **See and delete:** read, edit or delete any topic; removed lines are kept up to 30 days; deleting a chat does not delete its memory ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Scope:** each project has its own memory and never sees another project's; "Use account memory" off isolates a project ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Privacy:** on by default for personal plans ([post](https://claude.com/resources/articles/claudes-memory-works-everywhere-and-you-decide-whats-in-it)). Sensitive topics are excluded unless opted in; government IDs and financial account numbers are never saved ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)). Incognito chats neither read nor write memory ([help](https://support.claude.com/en/articles/12260368-use-incognito-chats)).
- **API memory tool:** the model asks for file operations under `/memories` and the app stores the files; the developer handles size caps, expiry and sensitive data ([docs](https://platform.claude.com/docs/en/agents-and-tools/tool-use/memory-tool)).
- **Failure:** a researcher got Opus 4.7 to write fake memories from an image in 5 of 10 runs ([Rehberger](https://embracethered.com/blog/posts/2026/breaking-opus-4.7-with-chatgpt/)).

### Claude Code

All from the [memory docs](https://code.claude.com/docs/en/memory).

- **Stored and written:** `CLAUDE.md` is what the person writes; auto memory is what the model writes (user, feedback, project, reference), one markdown file each with a modified time, plus a `MEMORY.md` index. On by default locally.
- **Retrieved:** the first 200 lines or 25 KB of the index load every session; other files are read when needed.
- **Scope:** per repository, machine-local; `CLAUDE.md` also has organisation, user and local levels.
- **Control:** plain files, `/memory` to open and switch off; the interface says when memories were saved or recalled.
- **Failure:** instructions are context, not enforcement; contradictions may be resolved arbitrarily; long files are followed less well.

### Gemini

- **Stored:** memory learned from chats, user-written instructions, and "task memory" for agent tasks (workflows, preferences, people) on higher plans ([release notes](https://gemini.google/release-notes/), [task memory](https://support.google.com/gemini/answer/18920874?hl=en&co=GENIE.Platform%3DDesktop)).
- **Written:** automatically while on ([help](https://support.google.com/gemini/answer/16598469?hl=en&co=GENIE.Platform%3DDesktop)).
- **See and delete:** a summary you change by prompting, with a change history ([help](https://support.google.com/gemini/answer/18617127?hl=en&co=GENIE.Platform%3DDesktop)). Removing a remembered thing can require deleting every chat that contains it ([help](https://support.google.com/gemini/answer/16598469?hl=en&co=GENIE.Platform%3DDesktop)).
- **Privacy:** temporary chats are not remembered; task memory is unavailable in the EEA, UK and several other countries ([Privacy Hub](https://support.google.com/gemini/answer/13594961?hl=en), [task memory](https://support.google.com/gemini/answer/18920874?hl=en&co=GENIE.Platform%3DDesktop)).
- **Failure:** Google names "over-personalization" and missing changes in people's lives ([post](https://blog.google/innovation-and-ai/products/gemini-app/personal-intelligence/)). A document could get a memory saved on the user's next "yes" ([Rehberger](https://embracethered.com/blog/posts/2025/gemini-memory-persistence-prompt-injection/)).

### Microsoft Copilot

- Microsoft 365 Copilot saves by default, asks before saving some things, shows "Memory updated" and merges entries over time ([help](https://support.microsoft.com/en-US/Microsoft-365-Copilot/manage-copilot-memory-in-microsoft-365-copilot)). Hidden document text could add and delete memories until a reported fix ([Rehberger](https://embracethered.com/blog/posts/2026/defcon-talk-copirate-365/)).

### What studies of these failures say (preprints)

- Facts injected through documents or web pages persist and act in later sessions; in a small manual test ChatGPT and Claude web stored the target in 24 of 25 cases ([arXiv 2605.15338](https://arxiv.org/html/2605.15338v2), first part read).
- Persistent attacks held on ChatGPT and Gemini, and none of the products tested offered a full return to a safe state ([arXiv 2610.28810](https://arxiv.org/html/2610.28810)).
- Models leak memories into unrelated domains and flatter what they remember ([PersistBench](https://arxiv.org/html/2602.01146v2), snippet); irrelevant memories crowd out the request ([OP-Bench](https://arxiv.org/html/2601.13722v2), snippet).

No study of users finding memory "creepy" was fetched.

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
