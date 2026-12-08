# Team workflow: agents build, the owner judges feel

zWork is built by one lead agent working with subagents. The owner (Zemu)
sets direction and does the final review of UI and how it feels. Everything
else (planning, building, testing, code review) is the agents' job, and must
be checked before it reaches the owner.

## Roles

| Role | Who | Does |
| --- | --- | --- |
| Lead | The main Claude session | Turns requests into phases, assigns work, merges, keeps the task list and Linear current, reports back |
| Planner | One high-effort session per large feature | Writes the phase plan as a doc PR (`docs/plans/…`): goal, phases, files, risks, how each phase is checked |
| Builder | A session or subagent per independent piece, in its own worktree | Implements one phase on its own branch; `ponytail` rules |
| Tester | Subagent, usually the builder's own follow-up | Runs `tsc`, unit tests, `taste-lint`, e2e, and drives the real UI on port 8788 |
| Reviewer | A fresh subagent (`ponytail-review` or `code-review`) | Reads the diff against main and the spec; reports bugs, not style |
| Owner | Zemu | Checks UI and feel from the Linear `UI review` queue; approves deploys, tags and releases |

## The loop for one piece of work

1. **Plan.** Small fixes skip this. A feature gets a plan doc PR from the
   planner first; the lead merges it when it is coherent.
2. **Build** on a branch named for the topic (`fix/…`, `feat/…`), in a git
   worktree. Commit and push after each meaningful step.
3. **Test** before review: types, unit, taste-lint, e2e, and a look in the real
   UI for anything visible.
4. **Review** by a subagent that did not write the code. The builder fixes
   what it finds.
5. **Open the PR** with: what changed for the user, what was checked, what was
   not, risks. If users can see the change, file the Linear `UI review` issue
   and link it from the PR.
6. **Merge** once CI is green and the review is clean. UI review by the owner
   happens after merge and comes back as new issues; it does not block merging
   unless the owner says so for that PR.
7. **Never without the owner's yes:** production deploys, production data
   writes, tags and releases, force-pushes.

## Keeping it cheap and fast

- **Reuse before you spawn.** An agent that already read the code has it in
  context and in a warm prompt cache. Send it the follow-up (`SendMessage`)
  instead of briefing a new one.
- **Match model to work.** Planning and design-heavy building: Opus, high
  effort. Mechanical edits, searches, test runs, link checks: Sonnet or Haiku.
- **Parallel only when independent.** Two builders never touch the same files.
  Pieces that must land together stay in one branch.
- **Briefs are complete.** A new agent gets the files, the goal, what done
  looks like, and the rules above, so it does not need to re-ask.

## Skills by job

| Job | Skill |
| --- | --- |
| Any code | `ponytail` |
| New or reshaped UI | `frontend-design` + `zwork-taste` (house rules in `design.md`) |
| Open creative choices: names, copy, concepts | `antialgorithm` (never for code) |
| UI copy, final generic-AI check | `antislop`, `antislop-copywriting`, `antislop-ui` |
| Code review | `ponytail-review` or `code-review` |
| Hard bugs | `diagnosing-bugs` |

## The owner's review queue

Linear, team `THE`, label `UI review`, assigned to the owner. One issue per PR
that changes what users see. The issue says where to look in the app and what
to judge (layout, motion, wording, feel). Findings come back as new issues for
the lead to schedule.
