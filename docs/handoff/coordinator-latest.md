# Coordinator handoff

Later work (cloud deploy, THE-150, THE-125): [2026-12-13-deploy-and-checks.md](2026-12-13-deploy-and-checks.md).

Written 2026-12-10 before a restart into a fresh cloud session. No agents are running. Every branch is pushed. Linear states match the list below.

## Done (PR open, QA passed, waiting for a merge)

| PR | Branch | Linear | What it does | CI |
| --- | --- | --- | --- | --- |
| 309 | `fix/stuck-scheduled-tasks` | THE-149 | Scheduled tasks no longer get stuck | green |
| 311 | `fix/scheduled-run-stopped-early` | THE-161 | A scheduled run no longer stops early. Stacked on 309, so merge 309 first | green |
| 310 | `fix/windows-preview-commands` | THE-136, THE-162 | Preview commands work on Windows | green |
| 321 | `fix/stop-stops-subagents` | THE-160 | Stop also stops helper agents, even one that hasn't started yet | green |
| 322 | `fix/windows-flaky-find-test` | THE-140 | Fixes the flaky Windows test `bare_names_find_the_outputs_folder` by giving it its own temp home folder | green |
| 323 | `perf/stable-cache-prefix` | THE-86 | Keeps the start of the prompt the same between turns, so the provider can cache it | green (CodeQL rust still running) |
| 324 | `fix/plain-error-messages` | THE-103 (UI review) | Errors read in plain words. A busy free model says "busy", not "check your internet" | green (CodeQL rust still running) |

Also done:
- THE-163 is Done (PR 318 merged).
- THE-110 (charts and diagrams in chat) already works in `Message.tsx`. It is In Review so Zemu can close it.

## In progress

- **PR 312, `feat/free-plan-free-models`, THE-147: needs a fix before merge.** The QA findings are in a comment on THE-147:
  - Two free models have no endpoints (`particle-ai/particle-1:free`, `baidu/ernie-5.5-flash-preview:free`). QA suggests `nvidia/nemotron-3.5-super-vl:free` and `google/gemma-4-31b-it:free` (both read images), plus `nvidia/nemotron-3-ultra-550b-a55b:free`.
  - Nothing remembers that a quota is used up, so a used-up model is tried again on every turn.
  - NVIDIA-tier usage isn't billed, it falls back only to GLM, and its header says "OpenRouter".
  - **Next step:** once Zemu picks the models, fix the list, add the quota skip and the NVIDIA billing, and re-run QA.
- **312 and 323 both change `cloud-src/api/src/main.rs`.** Whichever merges second needs a rebase.
- **Follow-ups on 323 (not blockers):** notes, widgets and memory still sit in the cached prefix. The test only covers `cached_prefix`. The cache hit rate was never measured.
- **Cleanup:** branch `fix/windows-ci-unzip` is redundant (main already uses Windows' own tar since PR 318). Delete it.

## Waiting on Zemu

1. Merges, in this order: 309, then 311, then 310, 321, 322, 323, 324.
2. Which free models PR 312 should use, and the privacy choice for them.
3. Windows tests for PRs 289 and 310. Keep 289 and close 288.
4. The two choices in PR 308.
5. A Z.ai key for THE-151 (skipped until then).
6. Direction on THE-77, 78, 79, 80 and 85 (see below).
7. Close THE-110 if it looks right.
8. Optional: turn on Auto mode for cloud sessions. In cloud, settings that try to allow everything are ignored. Bare tool names in `permissions.allow` (e.g. `"Bash"`, `"mcp__Linear"`) allow every use of that tool, and deny rules still win.

In Review and assigned to Zemu: THE-86, 100, 103, 110, 136, 140, 147, 149, 160, 161, 162.

## Next in the queue (each needs product direction first)

- THE-85: web app parity (analytics, plan, settings, accounts, billing).
- THE-79: voice and image generation.
- THE-80: marketing.
- THE-78: better artifacts (Zemu's).
- THE-77: Microsoft suite (Zemu's).
- THE-151: blocked on the Z.ai key.

THE-90 (GPT importer) is canceled. Don't pick it up.

## Notes for the next coordinator

- Read `docs/COORDINATOR.md` first.
- Keep 2–3 agents at a time. Use Sonnet for simple work, Opus for risky QA, and Opus on high effort for security.
- Merges, releases, tags and production deploys stay with Zemu.
- CI's Documentation Check sometimes fails on outside links (e.g. a Microsoft page returning 403). Re-run it; it isn't the PR's fault.
- Old agent worktrees may still sit under `.claude/worktrees/`. All their branches are pushed.
