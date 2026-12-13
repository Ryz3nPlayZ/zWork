# Memory engine spike: ai-memory v3.7.5 on macOS

Date: 2026-12-12. Plan item: Phase 2a in [the December plan](../plans/PHASES-2026-12.md) (THE-125).
Design background: [memory-design.md](memory-design.md), section 4.

**Result: the Mac half passes with the settings below. No overall decision yet: Windows is the gate and was not tested.**

Tested: the official `macos-aarch64` release (checksum verified), run in a sandbox with no internet
access and no access to the home folder, on a data folder whose path had spaces, accented letters and
Japanese characters. All notes were made up.

## Go / no-go

| Check | Mac | What was seen |
|---|---|---|
| Start and stop | Pass | Ready in 0.4 s. SIGTERM stops it and frees the port. After SIGKILL it restarts cleanly. A second copy on the same data folder is refused. |
| Paths with spaces and non-English letters | Pass | Init, write, search and restart all worked. |
| Search time, 500 facts | Pass | About 1 ms median, 1.2 ms p95, 10 ms worst. Writing took about 53 ms per note. |
| `embedding_provider = "none"` | Pass | Log confirms vector search is off and the models folder stays empty. |
| Nothing downloads or runs on a timer | Pass, with settings | With the settings below: one listening socket on localhost and no other connections in 5 minutes. One timer remains: the folder watcher rescans local files every 300 s (55 ms). |
| Purge really deletes | **Partial** | See "Deleting". The database is clean only after `compact`. Git history keeps the text. |
| Access control | Pass | `/mcp` without the token: 401. Wrong `Host` header: 403. `/healthz` is open. |
| Footprint | Fine | 53 MB binary (23 MB download), 46 to 63 MB memory when idle, 9 MB data for 506 notes. |
| Antivirus | Not tested | Needs Windows. |
| Windows | **Not tested** | Open upstream report [#2772](https://github.com/akitaonrails/ai-memory/issues/2772): the unsigned official binary is blocked by Smart App Control. |

## Settings zWork must set

The defaults are not usable as shipped:

- `embedding_provider = "none"`. The default fetches a model of about 87 MB in the background on first start.
- Its own port. The default port was already taken by another program on the test Mac.
- `[maintenance] enabled = false`. The default schedules three jobs.
- `[auto_improve.scheduler] enabled = false`. The default is on, though without a model provider it did not start.

Do not expose `ai-memory upgrade`; it downloads a new binary.

## Deleting

Planted markers, then searched every file in the data folder, including all git objects.

| After | Markdown file | `memory.sqlite` and WAL | Git history | Search |
|---|---|---|---|---|
| `delete-page` / `purge-project` | gone | **still there** | **still there** | not found |
| then `compact --confirm` | gone | gone | **still there** | not found |
| then stop, remove `wiki/.git`, start | gone | gone | gone | not found |

The server recreates the git history on start, with one commit of what is left, and search still
worked over all 500 facts. So a real "forget" in zWork is: delete or purge, compact, stop, remove
`wiki/.git`, start. The cost is losing undo history for every other note too. The project's own
lifecycle docs say a purge is not forensic erasure, so the app must not promise more than the steps
above give. Backups made earlier still hold the text.

## Search quality

- Exact words were found in Japanese, Chinese, French typed without accents and German typed without umlauts.
- Questions worded differently from the note mostly failed: 1 of 4 found. "When are we closed for the
  holidays" did not find a note saying the office is shut between Christmas and New Year.

This is the price of turning embeddings off. Having the agent search with several wordings may make up
for it; that was not tested. The SQLite full-text fallback would share the weakness.

## Still needed before a decision

1. The same run on a real Windows machine, with its antivirus on, using a signed or locally signed build.
2. A decision on the history-removing "forget", or an upstream option for it.
3. A recall test with realistic notes and questions, including the reworded ones above.

The 500 facts each carried a unique client name, so the 100% hit rate on them flatters the engine.
