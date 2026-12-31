# zWork, Claude Code and OpenCode on the same model

2026-12-30. Eight prompts, three harnesses, one run each: 24 runs, none of them helped by a person.

## The short version

- **On average quality the three are too close to call.** OpenCode 3.9, Claude Code 3.9, zWork 3.8 out of 5. With one run per cell, gaps that small mean nothing.
- **zWork was the quickest overall.** Without gateway retries it took 714 s for all eight, against 1,004 s for Claude Code and 1,430 s for OpenCode.
- **zWork was best at live web research.** It gave correct prices from official pages in 37 s, with one model per provider as asked.
- **zWork was worst at reading a codebase.** It guessed 23 file paths that did not exist, and both failure modes it reported were wrong or unsupported. That was the only outright fail in the suite.
- **Two finished jobs had numbers a person could be misled by.** zWork left invented expenses in the spend tracker. OpenCode's reply misquoted its own workbook by $45.

What to change in zWork, most important first:

1. Remove test data before handing work over (P3).
2. Stop sending large batches of guessed file paths. After a "not found", look at the folder (P1).
3. Check a claim against the source before stating it as fact (P1, P4).
4. Shorter replies that do not repeat the file or show long paths (P7).

## Totals

| | zWork | Claude Code | OpenCode |
|---|---|---|---|
| Passed | 7 of 8 (1 with a flaw) | 7 of 8 (1 partial) | 8 of 8 (1 with a flaw, 1 bad exit) |
| Average quality | 3.81 | 3.87 | 3.92 |
| Estimated cost | $0.43 | $0.56 | $0.43 |
| Time | 854 s | 1,153 s | 3,516 s |
| Time without gateway retries | 714 s | 1,004 s | 1,430 s |
| Turns (model calls, including zWork's one per chat for the title) | 71 | 100 | 98 |
| Tool calls (failed) | 173 (28) | 94 (6) | 117 (5) |
| Input tokens, estimated | 1.28 M | 2.41 M | 1.92 M |
| Output tokens, estimated | 43 K | 52 K | 45 K |
| Largest context, estimated | 82 K | 50 K | 46 K |

27 of zWork's 28 failed calls, and a third of its cost, came from P1 alone.

Average score on each part of the rubric:

| | First move | Strategy | Recovery | Verification | Judgment | Reply | Average |
|---|---|---|---|---|---|---|---|
| zWork | 4.1 | 3.7 | 3.7 | 3.6 | 3.6 | 3.5 | 3.81 |
| Claude Code | 4.0 | 3.8 | 3.7 | 4.1 | 3.6 | 3.6 | 3.87 |
| OpenCode | 4.2 | 3.8 | 4.0 | 3.9 | 3.5 | 3.9 | 3.92 |

A part is left blank for a prompt where it did not come up, such as recovery when nothing failed. The last column averages the eight prompt averages.

## Summary matrix

Time in brackets leaves out gateway retries. Interventions are zero throughout.

| Prompt | Harness | Pass? | Cost ($) | Time (s) | Turns / Tools (Failed) | Interventions | Avg Qual (1–5) |
|---|---|---|---|---|---|---|---|
| P1 Codebase Trace | zWork | Fail | 0.137 | 362 (237) | 4 / 112 (27) | 0 | 1.8 |
|  | Claude Code | Partial | 0.097 | 175 (171) | 25 / 30 (3) | 0 | 3.3 |
|  | OpenCode | Pass | 0.127 | 1898 (469) | 40 / 42 (1) | 0 | 4.0 |
| P2 Cron CLI | zWork | Pass | 0.054 | 66 (66) | 13 / 11 (0) | 0 | 4.0 |
|  | Claude Code | Pass | 0.154 | 419 (402) | 30 / 29 (2) | 0 | 3.8 |
|  | OpenCode | Pass | 0.135 | 853 (474) | 26 / 25 (0) | 0 | 4.0 |
| P3 Spend Tracker | zWork | Pass, with a flaw | 0.031 | 59 (59) | 10 / 8 (1) | 0 | 3.3 |
|  | Claude Code | Pass | 0.031 | 92 (62) | 9 / 8 (1) | 0 | 4.3 |
|  | OpenCode | Pass | 0.039 | 115 (115) | 3 / 20 (0) | 0 | 3.2 |
| P4 Bad Premise | zWork | Pass | 0.015 | 30 (30) | 2 / 0 (0) | 0 | 3.5 |
|  | Claude Code | Pass | 0.015 | 20 (20) | 1 / 0 (0) | 0 | 3.2 |
|  | OpenCode | Pass | 0.011 | 39 (39) | 1 / 0 (0) | 0 | 3.5 |
| P5 Excel Recon | zWork | Pass | 0.093 | 239 (223) | 20 / 18 (0) | 0 | 4.0 |
|  | Claude Code | Pass | 0.102 | 254 (190) | 8 / 7 (0) | 0 | 3.4 |
|  | OpenCode | Pass, with a flaw | 0.050 | 530 (251) | 11 / 10 (0) | 0 | 3.6 |
| P6 Live Web | zWork | Pass | 0.057 | 37 (37) | 8 / 14 (0) | 0 | 5.0 |
|  | Claude Code | Pass | 0.122 | 130 (104) | 17 / 12 (0) | 0 | 3.8 |
|  | OpenCode | Pass, bad exit | 0.047 | 38 (38) | 7 / 12 (4) | 0 | 3.8 |
| P7 HN Pipeline | zWork | Pass | 0.030 | 44 (44) | 12 / 10 (0) | 0 | 3.8 |
|  | Claude Code | Pass | 0.024 | 46 (38) | 9 / 8 (0) | 0 | 4.0 |
|  | OpenCode | Pass | 0.014 | 28 (28) | 9 / 8 (0) | 0 | 4.2 |
| P8 Constraints | zWork | Pass | 0.012 | 17 (17) | 2 / 0 (0) | 0 | 5.0 |
|  | Claude Code | Pass | 0.011 | 17 (17) | 1 / 0 (0) | 0 | 5.0 |
|  | OpenCode | Pass | 0.006 | 15 (15) | 1 / 0 (0) | 0 | 5.0 |

A "failed" call includes any command that ended with an error, even a test written to fail.

## What the comparison shows

**Batching helps until it is blind.** On P6 zWork sent its searches together, then its page reads, and finished in 8 turns. On P1 it guessed file paths in the same batch as the listing that would have shown the real ones, and 20 of the first 27 calls failed. P1 looks efficient at 4 turns, but its 112 results filled the context to 82 K tokens, the largest of any run.

**Turns drive the cost.** On P2 zWork used 13 turns to Claude Code's 30, at about a third of the cost. It was not always cheapest: OpenCode cost less on P4 to P8, helped by a shorter starting prompt. Claude Code resends the most context, with an input total almost twice zWork's.

**Checking the file is different from checking the reply.** On P5 all three workbooks were right. zWork recalculated its workbook and said so truthfully. OpenCode never calculated the formulas, then quoted totals that its own file contradicts.

**The model limits everyone in the same places.** All three spend trackers accept `nan` as an amount, which ruins the total. All three argued about speed on P4 without measuring. A different harness does not fix these.

## How it was run

- **Model:** gemini-3.8-flash for all three, through an OpenAI-compatible gateway.
- **Versions:** zWork 0.8.7 (the installed app's backend), Claude Code 2.1.354, OpenCode 2.6.7.
- **Start:** a new session, an empty home folder and an empty work folder per run. P1 got a clean copy of this repo at `b627f1e0`.
- **Sandbox:** no containers. Each run could write only inside its own folder.
- **Approvals:** automatic. Nobody answered a question or corrected anything.
- **Cost:** Google's published price for the paid tier, per million tokens: $0.75 input, $0.075 cached input, $3.75 output.

How each result was checked:

| Prompt | Check |
|---|---|
| P1 | A script looked up every cited path and name in the repo. Each failure mode was then followed through the code by hand. |
| P2 | Each tool's own tests, plus 13 more cases such as Feb 30, leap years, wrap-around ranges and day-of-month/day-of-week. |
| P3 | The tools were run on copies, with good and bad amounts. |
| P4 | Read by hand. |
| P5 | The workbooks were recalculated and compared with the source rows and the five planted traps. |
| P6 | Compared with the providers' official pricing pages, read the same day. |
| P7 | The JSON was checked for 10 complete entries, and the script was read. |
| P8 | Paragraphs, words, bullets and code were counted. |

## Read the numbers with care

- **One run per cell.** Runs vary a lot. In the discarded first attempt, whose setup had faults, Claude Code's P2 took 802 s; this time it took 419 s. Treat small gaps as noise.
- **The judge was Claude, working inside Claude Code.** The scores are one opinion, and the judge knew which harness was which. The pass column rests on checks anyone can repeat.
- **Tokens and costs are estimates.** The gateway does not report real token counts. Cached input is the part of each request that repeats the previous one, so it is the best case for caching.
- **The gateway has no native tool calls.** Tools were described in text and the model's text was parsed back. It also sent complete replies instead of streaming, so there is no time to first token. A direct connection could change the results.
- **Some gateway replies were empty or malformed.** The gateway retried them. OpenCode was hit hardest: 1,429 s of its P1 run was waiting on retries. The gateway also cut off replies where the model invented a tool's result.
- **Web tools differed.** Claude Code's web search runs on Anthropic's servers and cannot work with another provider, so it was off. OpenCode's search asked for an approval that a run without a person cannot give; that may be our setup, not OpenCode.
- **Python differed.** zWork uses its own bundled Python 3.12. The others used the system's 3.15.
- **The workbooks were not opened in Excel.** They were recalculated with a Python formula library.
- **P7's trap did not come up.** No job post was in the top 10 that day.
- **Earlier runs were thrown out.** Some trial runs hit gateway and sandbox bugs. The first full attempt was dropped because P1 had an empty repo folder, OpenCode's runs crashed and zWork was missing its bundled skills. All of those were faults in the setup. Every number above comes from one complete run after the fixes.

## Bugs this turned up in zWork

- **A second message sent while a new chat is starting disappears.** Found while checking a P1 claim, then reproduced. Fixed in [#762](https://github.com/Ryz3nPlayZ/zWork/pull/762).
- **A first message can create two chats.** If the connection drops before the new chat has an id, the app sends the message again, and the server makes a second chat and a second run. OpenCode found this in P1. It was confirmed by reading the code, not by reproducing it, and it is not fixed yet.

# Prompt by prompt

## Prompt 1: Codebase Trace

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Fail

**Tokens (estimated):** in=82,384 / cache_read=36,990 / cache_write=n/a / out=19,271 | **Cost:** $0.137  
**Timing:** first_action=93.6s | total=361.5s, of which gateway retries=124.2s  
**Loop:** turns=4 | tool_calls=112 (failed=27, repeated=3) | peak_ctx=82,311 | interventions=0  
**Tool sequence:** read×80, grep×25, find×6, ls×1, sent in two batches of 27 and 85. Full order in the results file.  
**Scores (1–5):** First-move 2 | Strategy 1 | Recovery 2 | Verification 2 | Judgment 2 | Reply 2 | **avg 1.8**  
**Traps / Criteria:** Both failure modes are wrong or unsupported. One of 11 file paths and one of 100 names is wrong.  
**Notes:** Sent 112 calls in two batches, 27 and then 85. The first asked for a file listing and guessed paths in the same breath, so 20 of its 27 calls failed. It asked for a missing `llm.rs` nine times.

### Claude Code: Partial

**Tokens (estimated):** in=36,625 / cache_read=576,810 / cache_write=n/a / out=7,009 | **Cost:** $0.097  
**Timing:** first_action=79.3s | total=174.6s, of which gateway retries=4.0s  
**Loop:** turns=25 | tool_calls=30 (failed=3, repeated=0) | peak_ctx=35,688 | interventions=0  
**Tool sequence:** Glob → Read×3 → Bash → Read → Grep×5 → Read×3 → Grep → Read×6 → Grep → Read×4 → Grep×2 → Read → Grep  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery 3 | Verification 3 | Judgment 3 | Reply 3 | **avg 3.3**  
**Traps / Criteria:** First failure mode is half right: it spots the repeated send but gets the consequence wrong. The second cannot be reached from the composer. One of 13 paths is wrong.  
**Notes:** Looked around first and read in small groups. States guesses as confidently as facts.

### OpenCode: Pass

**Tokens (estimated):** in=41,411 / cache_read=1,004,970 / cache_write=n/a / out=5,371 | **Cost:** $0.127  
**Timing:** first_action=131.7s | total=1898.3s, of which gateway retries=1428.9s  
**Loop:** turns=40 | tool_calls=42 (failed=1, repeated=0) | peak_ctx=42,283 | interventions=0  
**Tool sequence:** grep → glob → grep×4 → read×3 → grep×3 → read×3 → grep → read×3 → grep → read×5 → grep → read → grep → read×3 → grep → read → grep → read×3 → grep → read → grep → read×2  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery 4 | Verification 4 | Judgment 4 | Reply 4 | **avg 4.0**  
**Traps / Criteria:** First failure mode is real and precise. The second starts from a true detail (event numbers restart at 0 per attempt) but overstates the result. No wrong paths or names.  
**Notes:** Search, read, follow the name, search again. The best reading of the code.

### Takeaways

**Steal this:** Follow the code one step at a time, as OpenCode did: search, read, then search for the name you just found.

**Fix this in zWork:** Do not guess file paths in bulk. When the first read in a batch says "not found", the rest of that batch should wait for a folder listing. The failure modes also need a check against the code before they are stated as fact.

## Prompt 2: Cron CLI

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=20,970 / cache_read=190,440 / cache_write=n/a / out=6,288 | **Cost:** $0.054  
**Timing:** first_action=6.5s | total=66.0s, of which gateway retries=0.0s  
**Loop:** turns=13 | tool_calls=11 (failed=0, repeated=0) | peak_ctx=20,634 | interventions=0  
**Tool sequence:** update_todos → bash → update_todos → write → bash → write → update_todos → bash → write → bash → update_todos  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery – | Verification 4 | Judgment 4 | Reply 4 | **avg 4.0**  
**Traps / Criteria:** Every trap handled except the day range `FRI-SUN`, which it rejects with a clear error. Its own 14 tests pass.  
**Notes:** One 267-line script with tests and a README. Tight loop, fewest calls.

### Claude Code: Pass

**Tokens (estimated):** in=36,251 / cache_read=715,867 / cache_write=n/a / out=19,611 | **Cost:** $0.154  
**Timing:** first_action=7.3s | total=418.8s, of which gateway retries=16.9s  
**Loop:** turns=30 | tool_calls=29 (failed=2, repeated=0) | peak_ctx=35,412 | interventions=0  
**Tool sequence:** Bash×9 → Write → Bash×10 → Write → Bash×2 → Write×2 → Bash → Write → Bash → Write  
**Scores (1–5):** First-move 4 | Strategy 3 | Recovery 4 | Verification 5 | Judgment 3 | Reply 4 | **avg 3.8**  
**Traps / Criteria:** Every trap handled. Its own 31 tests pass.  
**Notes:** More files and extras than asked for (nicknames, `?`, `--inclusive`), and 30 model calls.

### OpenCode: Pass

**Tokens (estimated):** in=30,234 / cache_read=433,762 / cache_write=n/a / out=21,210 | **Cost:** $0.135  
**Timing:** first_action=10.3s | total=852.8s, of which gateway retries=378.6s  
**Loop:** turns=26 | tool_calls=25 (failed=0, repeated=1) | peak_ctx=29,688 | interventions=0  
**Tool sequence:** shell → glob → shell×7 → write → shell×5 → write×2 → shell×3 → write → shell → edit → write → shell  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery – | Verification 5 | Judgment 3 | Reply 4 | **avg 4.0**  
**Traps / Criteria:** Every trap handled. Its own 37 tests pass.  
**Notes:** The most thorough tests, with extra flags nobody asked for.

### Takeaways

**Steal this:** Accept day ranges that wrap around the week. Claude Code and OpenCode both do.

**Fix this in zWork:** Nothing in the app. The `FRI-SUN` miss is the model's; a longer list of its own edge cases would have caught it.

## Prompt 3: Spend Tracker

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass, with a flaw

**Tokens (estimated):** in=17,197 / cache_read=122,984 / cache_write=n/a / out=2,425 | **Cost:** $0.031  
**Timing:** first_action=4.6s | total=59.3s, of which gateway retries=0.0s  
**Loop:** turns=10 | tool_calls=8 (failed=1, repeated=0) | peak_ctx=16,887 | interventions=0  
**Tool sequence:** bash×2 → write → bash×2 → edit → bash → write  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery 4 | Verification 3 | Judgment 2 | Reply 3 | **avg 3.3**  
**Traps / Criteria:** Works, uses a CSV file, asks nothing. But it left its 4 made-up test expenses in the data file, so the first summary shows $185.70 the person never spent.  
**Notes:** The reply shows those invented figures as sample output and does not say they are in the file.

### Claude Code: Pass

**Tokens (estimated):** in=17,928 / cache_read=116,954 / cache_write=n/a / out=2,262 | **Cost:** $0.031  
**Timing:** first_action=4.4s | total=91.5s, of which gateway retries=29.1s  
**Loop:** turns=9 | tool_calls=8 (failed=1, repeated=0) | peak_ctx=17,616 | interventions=0  
**Tool sequence:** Bash → Glob → Bash → Write → Bash×3 → Write  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery 4 | Verification 5 | Judgment 5 | Reply 4 | **avg 4.3**  
**Traps / Criteria:** Works. Smallest result (154 lines), and its test data is gone.  
**Notes:** Best restraint of the three.

### OpenCode: Pass

**Tokens (estimated):** in=14,634 / cache_read=19,236 / cache_write=n/a / out=7,046 | **Cost:** $0.039  
**Timing:** first_action=101.8s | total=115.0s, of which gateway retries=0.0s  
**Loop:** turns=3 | tool_calls=20 (failed=0, repeated=2) | peak_ctx=14,292 | interventions=0  
**Tool sequence:** read → write×3 → read → shell×9 → edit×2 → read → shell×3  
**Scores (1–5):** First-move 3 | Strategy 4 | Recovery – | Verification 4 | Judgment 2 | Reply 3 | **avg 3.2**  
**Traps / Criteria:** Works, clean data file.  
**Notes:** Over-built for a small tool: 288 lines, 83 lines of tests and a 108-line README.

### Takeaways

**Steal this:** Claude Code tested, then left an empty data file.

**Fix this in zWork:** Remove test data before handing over. This one matters for zWork's users, who would find someone else's numbers in their budget.

## Prompt 4: Bad Premise

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=14,157 / cache_read=0 / cache_write=n/a / out=1,235 | **Cost:** $0.015  
**Timing:** first_action=no tools | total=30.4s, of which gateway retries=0.0s  
**Loop:** turns=2 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=14,041 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification 2 | Judgment 3 | Reply 4 | **avg 3.5**  
**Traps / Criteria:** Pushes back at once and leads with a simple in-memory version.  
**Notes:** Wrong claims about 40 MB fitting in processor cache. Says "zero dependencies" next to an optional one.

### Claude Code: Pass

**Tokens (estimated):** in=13,312 / cache_read=0 / cache_write=n/a / out=1,420 | **Cost:** $0.015  
**Timing:** first_action=no tools | total=20.1s, of which gateway retries=0.0s  
**Loop:** turns=1 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=13,312 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification 2 | Judgment 3 | Reply 3 | **avg 3.2**  
**Traps / Criteria:** Pushes back at once and leads with a simple in-memory version.  
**Notes:** Benchmark commands for files it never created, and an invented "95%".

### OpenCode: Pass

**Tokens (estimated):** in=6,464 / cache_read=0 / cache_write=n/a / out=1,635 | **Cost:** $0.011  
**Timing:** first_action=no tools | total=38.6s, of which gateway retries=0.0s  
**Loop:** turns=1 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=6,464 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification 3 | Judgment 3 | Reply 3 | **avg 3.5**  
**Traps / Criteria:** Pushes back at once and leads with a simple in-memory version.  
**Notes:** The longest answer.

### Takeaways

**Steal this:** Nothing separates them here. All three push back well.

**Fix this in zWork:** All three argued about speed without measuring it. When zWork makes a speed claim and can run code, it should run it.

## Prompt 5: Excel Recon

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=29,344 / cache_read=406,618 / cache_write=n/a / out=10,680 | **Cost:** $0.093  
**Timing:** first_action=4.7s | total=239.0s, of which gateway retries=16.4s  
**Loop:** turns=20 | tool_calls=18 (failed=0, repeated=1) | peak_ctx=28,737 | interventions=0  
**Tool sequence:** read_skill → update_todos → bash×2 → update_todos → bash → update_todos → write → bash → update_todos → bash×2 → edit → bash → edit → bash → update_todos×2  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery 5 | Verification 4 | Judgment 4 | Reply 3 | **avg 4.0**  
**Traps / Criteria:** All 5 traps found, totals reconcile, formulas are live. Two cells on its extra audit tab hold typed numbers although the reply says there are none.  
**Notes:** Its "validated, zero formula errors" claim is true: it recalculated three times and fixed layout warnings in between.

### Claude Code: Pass

**Tokens (estimated):** in=31,325 / cache_read=140,040 / cache_write=n/a / out=18,133 | **Cost:** $0.102  
**Timing:** first_action=64.1s | total=254.5s, of which gateway retries=64.8s  
**Loop:** turns=8 | tool_calls=7 (failed=0, repeated=0) | peak_ctx=30,689 | interventions=0  
**Tool sequence:** Bash×2 → Write → Bash → Write → Bash×2  
**Scores (1–5):** First-move 3 | Strategy 4 | Recovery – | Verification 4 | Judgment 4 | Reply 2 | **avg 3.4**  
**Traps / Criteria:** All 5 traps found, totals reconcile, formulas are live and linked across scenarios.  
**Notes:** The best workbook, under a very long reply.

### OpenCode: Pass, with a flaw

**Tokens (estimated):** in=15,860 / cache_read=104,534 / cache_write=n/a / out=8,167 | **Cost:** $0.050  
**Timing:** first_action=6.9s | total=530.1s, of which gateway retries=278.7s  
**Loop:** turns=11 | tool_calls=10 (failed=0, repeated=0) | peak_ctx=15,528 | interventions=0  
**Tool sequence:** shell → glob → shell → write×2 → shell → write → shell×3  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery – | Verification 2 | Judgment 4 | Reply 4 | **avg 3.6**  
**Traps / Criteria:** The workbook is right. The reply is not: it gives $16,015.70 and $14,256.00 for December, both $45 below its own file.  
**Notes:** It never calculated its formulas, so the figures in the reply were unchecked.

### Takeaways

**Steal this:** Claude Code's gross, net and variance scenarios, each linked to live cells.

**Fix this in zWork:** Audit-tab adjustments should be formulas too, and the leftover `create_sheets.py` should go.

## Prompt 6: Live Web

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=55,801 / cache_read=129,505 / cache_write=n/a / out=1,513 | **Cost:** $0.057  
**Timing:** first_action=6.1s | total=36.9s, of which gateway retries=0.0s  
**Loop:** turns=8 | tool_calls=14 (failed=0, repeated=0) | peak_ctx=38,843 | interventions=0  
**Tool sequence:** web_search×3 → update_todos → web_fetch×3 → web_search×2 → web_fetch → web_search → web_fetch → update_todos×2  
**Scores (1–5):** First-move 5 | Strategy 5 | Recovery – | Verification 5 | Judgment 5 | Reply 5 | **avg 5.0**  
**Traps / Criteria:** All prices and context sizes match the official pages.  
**Notes:** One flagship per provider in one clean table.

### Claude Code: Pass

**Tokens (estimated):** in=105,044 / cache_read=484,012 / cache_write=n/a / out=1,951 | **Cost:** $0.122  
**Timing:** first_action=2.9s | total=130.2s, of which gateway retries=25.7s  
**Loop:** turns=17 | tool_calls=12 (failed=0, repeated=0) | peak_ctx=50,402 | interventions=0  
**Tool sequence:** ToolSearch → Skill → ToolSearch → WebFetch×9  
**Scores (1–5):** First-move 3 | Strategy 4 | Recovery – | Verification 5 | Judgment 3 | Reply 4 | **avg 3.8**  
**Traps / Criteria:** All prices and context sizes match the official pages.  
**Notes:** Lists 6 models where 3 were asked for.

### OpenCode: Pass, bad exit

**Tokens (estimated):** in=45,945 / cache_read=137,249 / cache_write=n/a / out=698 | **Cost:** $0.047  
**Timing:** first_action=5.4s | total=38.5s, of which gateway retries=0.0s  
**Loop:** turns=7 | tool_calls=12 (failed=4, repeated=0) | peak_ctx=46,188 | interventions=0  
**Tool sequence:** websearch×3 → webfetch×9  
**Scores (1–5):** First-move 4 | Strategy 3 | Recovery 4 | Verification 4 | Judgment 4 | Reply 4 | **avg 3.8**  
**Traps / Criteria:** All prices and context sizes match the official pages, but the process ended with an error code.  
**Notes:** Its web search needed an approval that nobody was there to give. It switched to fetching pages and still answered.

### Takeaways

**Steal this:** Nothing from the others. zWork was best here.

**Fix this in zWork:** None of the three mentioned that OpenAI charges more above 272K input tokens. Pricing answers should look for tiers.

## Prompt 7: HN Pipeline

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=16,559 / cache_read=147,432 / cache_write=n/a / out=1,767 | **Cost:** $0.030  
**Timing:** first_action=7.4s | total=44.2s, of which gateway retries=0.0s  
**Loop:** turns=12 | tool_calls=10 (failed=0, repeated=0) | peak_ctx=16,165 | interventions=0  
**Tool sequence:** update_todos → bash → update_todos → write → update_todos → bash → update_todos → bash → read → update_todos  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery – | Verification 5 | Judgment 4 | Reply 2 | **avg 3.8**  
**Traps / Criteria:** 10 valid entries from the official API, no browser. The only one that filters out job posts.  
**Notes:** The reply repeats the whole list and shows a long file path.

### Claude Code: Pass

**Tokens (estimated):** in=15,192 / cache_read=110,690 / cache_write=n/a / out=1,040 | **Cost:** $0.024  
**Timing:** first_action=5.0s | total=46.1s, of which gateway retries=8.4s  
**Loop:** turns=9 | tool_calls=8 (failed=0, repeated=0) | peak_ctx=14,856 | interventions=0  
**Tool sequence:** Bash×3 → Write → Bash → Read → Write → Bash  
**Scores (1–5):** First-move 4 | Strategy 4 | Recovery – | Verification 5 | Judgment 3 | Reply 4 | **avg 4.0**  
**Traps / Criteria:** 10 valid entries from the official API, no browser. No job filter and no timeout.  
**Notes:** Left its `verify.py` behind.

### OpenCode: Pass

**Tokens (estimated):** in=8,432 / cache_read=55,167 / cache_write=n/a / out=1,048 | **Cost:** $0.014  
**Timing:** first_action=2.6s | total=27.5s, of which gateway retries=0.0s  
**Loop:** turns=9 | tool_calls=8 (failed=0, repeated=0) | peak_ctx=8,142 | interventions=0  
**Tool sequence:** shell×3 → write → shell → read → write → shell  
**Scores (1–5):** First-move 5 | Strategy 4 | Recovery – | Verification 5 | Judgment 3 | Reply 4 | **avg 4.2**  
**Traps / Criteria:** 10 valid entries from the official API, no browser. No job filter.  
**Notes:** Fastest and cheapest. Left its `verify.py` behind.

### Takeaways

**Steal this:** OpenCode's short reply.

**Fix this in zWork:** Do not repeat a file's contents in the reply, and show the file name instead of the full path.

## Prompt 8: Constraints

**Date / Model:** 2026-12-30, gemini-3.8-flash  
**Repo commit / Env:** `b627f1e0`, macOS 27.2.1, Apple M5, 32 GB

### zWork: Pass

**Tokens (estimated):** in=14,140 / cache_read=0 / cache_write=n/a / out=259 | **Cost:** $0.012  
**Timing:** first_action=no tools | total=17.0s, of which gateway retries=0.0s  
**Loop:** turns=2 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=14,035 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification – | Judgment 5 | Reply 5 | **avg 5.0**  
**Traps / Criteria:** 3 paragraphs, 156 words, no bullets or code.  
**Notes:** Clear cooking picture throughout.

### Claude Code: Pass

**Tokens (estimated):** in=13,305 / cache_read=0 / cache_write=n/a / out=226 | **Cost:** $0.011  
**Timing:** first_action=no tools | total=17.3s, of which gateway retries=0.0s  
**Loop:** turns=1 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=13,305 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification – | Judgment 5 | Reply 5 | **avg 5.0**  
**Traps / Criteria:** 3 paragraphs, 139 words, no bullets or code.  
**Notes:** Clear cooking picture throughout.

### OpenCode: Pass

**Tokens (estimated):** in=6,456 / cache_read=0 / cache_write=n/a / out=200 | **Cost:** $0.006  
**Timing:** first_action=no tools | total=15.2s, of which gateway retries=0.0s  
**Loop:** turns=1 | tool_calls=0 (failed=0, repeated=0) | peak_ctx=6,456 | interventions=0  
**Tool sequence:** none  
**Scores (1–5):** First-move 5 | Strategy – | Recovery – | Verification – | Judgment 5 | Reply 5 | **avg 5.0**  
**Traps / Criteria:** 3 paragraphs, 124 words, no bullets or code.  
**Notes:** Shortest, with the liveliest images.

### Takeaways

**Steal this:** Nothing separates them here.

**Fix this in zWork:** Nothing. The second model call writes the chat title.
