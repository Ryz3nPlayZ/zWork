# Memory

zWork remembers things between chats: preferences, people, decisions,
plans and facts. Each memory is a plain Markdown file on the person's
computer. Nothing is uploaded anywhere except to the model the person
picked, as part of the chat prompt.

Code: `sidecar-rust/src/memory/` (`mod.rs` switch, prompt summary and tools;
`store.rs` files and search index; `capture.rs` background observer).
Credits for ported code: `THIRD_PARTY_NOTICES.md`.

## Where the files live

```
~/.zwork/memory/                  one .md file per memory ($ZWORK_HOME/memory)
~/.zwork/memory/meetings/         meeting notes (written by meeting memory)
~/.zwork/memory-index.sqlite      search index, rebuilt from the files
```

A memory's id is its path under `memory/` without `.md`, for example
`prefers-uk-spelling` or `meetings/2026-12-16-weekly-sync`. Ids may use
letters, digits, `-`, `_`, spaces and `/` for subfolders; no part may start
with a dot.

The files are the source of truth. Edit, add or delete them in any editor,
or from another program: before every search zWork compares each file's
modified time and size with the index and re-reads the ones that changed.
Deleting the index is safe.

## Note format

The format matches basic-memory's, so a basic-memory folder and this one
can be read by either tool.

```markdown
---
title: Weekly sync with Dana
type: meeting
tags: [acme, invoices]
permalink: meetings/2026-12-16-weekly-sync
source: meeting
created: 2026-12-16T15:00:00Z
updated: 2026-12-16T15:40:00Z
---

Agreed to move invoicing to the 1st of the month.

## Observations
- [decision] Invoices go out on the 1st #billing (from March)
- [person] Dana runs finance at Acme

## Relations
- works_with [[Dana]]
- relates_to [[Billing]]
```

- `title` is required; everything else is optional. Unknown front-matter
  keys (and nested values) are kept when zWork rewrites the file.
- `type` is the kind shown in Settings. zWork's own are `fact`,
  `preference`, `person`, `decision` and `plan`; any other word works.
  `preference` and `person` memories go into every chat in full; the rest
  appear as a title index the assistant can open with `recall_memory`.
- `tags` may be a `[a, b]` list, a `- a` block list or `a, b`.
- `source` says who wrote it: `you` (Settings), `chat` (the assistant or
  the background observer), `scheduled job`, `earlier memory` (imported from
  the old `USER.md` / `MEMORY.md`). Meeting memory should use `meeting`.
- `[[Title]]` anywhere in the body links to another memory by title.

### For meeting memory

Write one file per meeting to `~/.zwork/memory/meetings/<date>-<slug>.md`
in the format above with `type: meeting` and `source: meeting`. Use
`paths::home_dir().join("memory").join("meetings")` (it respects
`ZWORK_HOME`); create the folder if it's missing and write atomically
(`paths::replace_file`). No other registration is needed: the next search
indexes the file, and it shows up in Settings > Memory.

## How memories get saved

1. **The person** adds, edits or deletes them in Settings > Memory.
2. **The assistant** calls `save_memory` when asked to remember, fix or
   forget something. Scheduled jobs may save without approval.
3. **The background observer** (`capture.rs`, ported from claude-mem) reads
   each finished turn the person typed, in one extra model call on the same
   model, and saves at most three notes, or nothing. Passwords, keys and
   card numbers are scrubbed before anything is written.

## Turning it off

Settings > Memory > "Remember things between chats" sets `memory_off` in
`settings.json`. While off: no summary in the prompt, no memory tools, no
background capture. The files stay on disk until the person deletes them.

## API (local backend)

| Method | Path | Does |
| --- | --- | --- |
| GET | `/api/memory` | `{ enabled, folder, entries }` |
| POST | `/api/memory` | add `{ title, body, kind }` |
| PUT | `/api/memory` | change `{ id, title?, body?, kind? }` |
| DELETE | `/api/memory?id=…` | delete one; with no `id`, delete all |
| PUT | `/api/settings` | `{ memory_enabled: bool }` |
