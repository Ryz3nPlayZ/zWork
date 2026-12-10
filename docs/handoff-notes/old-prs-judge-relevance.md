---
name: old-prs-judge-relevance
description: "When merging a batch of PRs, months-old ones are checked for relevance and closed if superseded, not merged as new code"
metadata:
  node_type: memory
  type: feedback
  modified: 2026-12-07T13:04:54.364Z
---

PRs that are months old get checked first: are they still even partly relevant, or already fixed or superseded on main? If they're stale, close them with a one-line reason rather than merging them.

**Why:** on 2026-12-07 the user said old PRs "were fixed or sort of dont make sense to treat like new important code to merge". That came up over #152 (a Playwright decision note) and #176 (a README already on main).

**How to apply:** in any "merge them all" pass, split the PRs into recent work (merge it) and old work (judge relevance, then close it or bring it up to date). Say which ones were closed and why.
