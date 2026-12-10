---
name: team-workflow-rules
description: "STANDING RULES (2026-12-08): lead agent + reused subagents; skill per job (ponytail code, frontend-design UI, antialgorithm creative, antislop copy); every UI PR gets a Linear THE \"UI review\" issue assigned to the owner"
metadata:
  node_type: memory
  type: feedback
  modified: 2026-12-08T04:23:34.937Z
---

The owner wants agents to do planning, building, testing and review, and to keep only the final UI/feel review. Written up in the repo as CLAUDE.md "How the team works" and docs/TEAM-WORKFLOW.md.

- Reuse existing agents/sessions (warm context + prompt cache) before spawning new ones.
- Code: `ponytail`. New/reshaped UI: `frontend-design` + zwork-taste. Open creative choices: `antialgorithm` (not for code, it can hurt quality). Copy / generic-AI pass: `antislop`.
- Every PR users can see → Linear issue in team THE, label "UI review", assigned to the owner (Linear user Zemu Liu), linked from the PR.
- Document everything in git: one topic per branch, plain commit messages, PR bodies saying what was and wasn't checked.

**Why:** the owner has good taste and intuition and wants to spend time only on feel; everything else should arrive already checked.
**How to apply:** follow on every task; see [[auto-commit-push-after-each-step]] and [[refer-to-design-rules]].
