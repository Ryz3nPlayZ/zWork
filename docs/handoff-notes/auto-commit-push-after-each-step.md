---
name: auto-commit-push-after-each-step
description: "User wants work auto-committed + pushed to GitHub after every step (machine may be lost at any time); supersedes the prior 'commit only when asked' rule"
metadata: 
  node_type: memory
  type: feedback
---

After every coherent step of work, commit AND push to GitHub immediately. Do not wait to be asked.

**Why:** the user may lose this computer at any moment, so uncommitted/unpushed work is likely lost. Stated 2026-06-25: "from now on i need you to basically auto commit and push to github after every step. this is because i may lose this computer at any moment."

**How to apply:**
- This SUPERSEDES the earlier "commit/push only when the user asks" constraint.
- Group work into sensible commits (one per coherent step/unit), type-check/build when practical, then `git add -A && git commit && git push origin <branch>`.
- Still avoid force-pushing shared branches without confirmation, and do NOT merge to `main` or tag a release without an explicit ask (tagging needs the version-sync check — see [[release-version-sync-check]]).
- Repo: `the repo root`; origin = `https://github.com/Ryz3nPlayZ/zWork.git`; typical working branch `feat/rust-backend-rewrite`.
