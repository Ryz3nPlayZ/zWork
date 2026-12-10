---
name: interrogate
description: "Use for \"interrogate\", \"adversarial review\", \"challenge this\", \"stress test this code\", \"find blind spots\", or \"tear this apart\", and for the reviewer's pass on risky PRs (agent loop, tools, auth, payments, file or shell access). Two adversaries try to break a change, and only findings proven by a run survive."
disable-model-invocation: true
---

# Interrogate

Adapted from Lauren Tan's pstack `interrogate` (MIT, see LICENSE). pstack's version runs through its `arena` skill and Cursor model slugs; this one is self-contained for Claude Code.

Adversaries try to break a change or a design. A finding survives only when a run proves it. Report the findings. Do not apply fixes.

## Frame

The scope is what you were given. Otherwise it is the branch diff from its merge base with `origin/main`, through the working tree. Restate the intent in two or three sentences from the Linear issue, the commits and the PR description. If the intent is unclear, say so in the report instead of guessing.

## Fan out

Two adversaries, not more: usage matters more than speed here. Give each its own git worktree off the branch (`git worktree add ../interrogate-<n> HEAD`), copy any uncommitted changes in, and start both in one message with the Agent tool, in the background. Give each the scope, the intent, its worktree path, one angle (adversary 1: inputs, edge cases and error paths; adversary 2: concurrency, state, security and the boundaries in `principle-boundary-discipline`), and this brief:

> Break this change. Prove each finding with a run against the real code, such as a failing test, a repro script, or command output that shows the wrong behavior. For a design or plan, run a prototype or probe the current tree. Keep repros in your own worktree. Report each finding with a title, the exact command, the output it printed, and the output the intent requires. Leave out anything you did not run. That covers style, naming, structure, and risks that need a future change to matter. No findings is a valid result. Never use port 8787; start any backend on 8788.

## Verify

Rerun each finding's command yourself. Keep a finding when the output shows the failure and the failure breaks the intent. Drop the rest. Merge findings that share a root cause. Remove the worktrees when done.

## Output

- **Intent**: the restatement.
- **Findings**: for each verified finding, the command, its output, how it breaks the intent, and which adversary found it. Say "no verified findings" when none survive.
- **Dropped**: for each adversary, the count of dropped findings and why.

A verified finding is a merge blocker (CONSTRAINTS.md). Turn it into a failing test before anyone fixes it.
