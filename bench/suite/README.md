# Harness suite: zWork, Claude Code and OpenCode

Eight prompts run on three agent harnesses with the same model. The latest results are in [REPORT.md](REPORT.md), and the numbers behind them in `results/`.

```bash
export SUITE_BASE_URL=https://your-provider/v1 SUITE_API_KEY=... SUITE_MODEL=your-model
python3 bench/suite/run.py --out /tmp/suite
python3 bench/suite/run.py --out /tmp/suite --harness zwork --prompts p2-cron,p5-excel
```

You need the zWork app installed (or `ZWORK_BIN` pointing at its backend), plus `claude` and `opencode` on your PATH. The provider must accept OpenAI-style chat requests. `proxy.py` translates for Claude Code and logs the tokens of every call.

There are no containers. Each run gets an empty home folder and, on macOS, a sandbox that stops it writing anywhere else. Other systems run without the sandbox. zWork's runtime (about 900 MB) is installed once in the output folder and shared, and caches are deleted after each run. Delete the output folder when you're done.

The runner measures; it does not grade. Each run leaves its files in `work/`, its events in `events.jsonl` and its numbers and reply in `result.json`. REPORT.md says how each prompt was checked.
