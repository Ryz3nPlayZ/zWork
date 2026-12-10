---
name: lite-bench-zwork-vs-opencode
description: "bench/lite (Docker-free zWork vs opencode benchmark) — how to run it, provider gotchas, and the non-obvious quirks found building it"
metadata:
  node_type: memory
  type: project
  modified: 2026-11-16T00:00:00.000Z
---

`python3 bench/lite/run.py --provider ollama --reps 2 --parallel 4` (12 hidden-test tasks; results in bench/lite/runs/<ts>/report.md). Since 2026-10-03 the DeepSeek key's balance is exhausted (402), so use `--provider ollama` (gpt-oss:120b-cloud via the local daemon, free tier). `BENCH_OLLAMA_URL` routes through a logging proxy.

Since 2026-11-16 the preferred run is `--provider zai` (GLM 5.3, Z.ai coding plan; user asked to bench "with the glm 5.3 credentials i have for both"). 17 tasks: 12 code/file + 5 office paperwork (expense-report, invoice-reconcile, client-letters, weekly-payroll, contract-summary).
- zWork's and opencode's Z.ai keys are DIFFERENT (both work); each harness uses its own (zWork: Application Support/zWork/state/secrets.json `zai-coding-plan`; opencode: ~/.local/share/opencode/auth.json). Never print them.
- A bench ZWORK_HOME needs `"api_keys": {"<credential>": ""}` in settings.json — zWork loads a non-built-in credential's key from secrets.json only when settings lists it; without it the run ends at once with `needs_setup`.
- GLM baseline `20261116-001151` (zWork bcad87c): opencode 32/34, zWork 30/34. zWork's misses were "didn't check its result" → product prompt got a "Check before you say it's done" section (66636d9); affected tasks then 3/3. rename-symbol prompt and client-letters grader were fixed after that run, so later runs aren't strictly comparable on those two tasks.

Non-obvious:
- opencode resolves its project from `$PWD`, not the process cwd — without `PWD=<workdir>` it escaped into the zWork checkout and edited task seeds. The runner flags runs whose events mention `bench/lite/tasks/`.
- A fresh opencode `XDG_CONFIG_HOME` stalls on first start; the runner keeps a persistent config dir and does a warm-up.
- Ollama cloud sometimes aborts a stream with a bare `{"error":...}` line (no `data:`) and fails *deterministically* for that exact context. zWork now surfaces that message and appends an unpersisted, attempt-numbered user nudge on retries steering to "write a file, then bash" (ed6f7cb, d69da70); it rescued 3 of 4 failing turns.
- organize-files fails for both harnesses on model mistakes (collision order, manifest sort); the grader is fair.

**Why:** the user asked (2026-10-03) to benchmark zWork's harness against opencode and improve zWork from the findings.
**How to apply:** rebuild `sidecar-rust` in release mode before re-running; compare against baseline run 20261003-233752 (both harnesses 20/24). Related: [[pi-harness-port-status]].
