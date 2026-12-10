# Constraints

The bar every change to zWork meets before it merges. Agents read this before
they call work done, and reviewers check against it. Only the owner changes it.
`scripts/floor-guard.mjs` checks the floor on every pull request, and it flags
any rule or number below that gets loosened or removed.

## Floor (always, on every PR)

- No new suppression without a reason: `@ts-ignore`, `@ts-nocheck`, `eslint-disable`, `#[allow(...)]`, `# noqa`, `# type: ignore`, `nosemgrep`, `gitleaks:allow`. A suppression that says why is allowed: `#[allow(x, reason = "...")]`, `eslint-disable-next-line rule -- why`, `@ts-expect-error why`.
- No test made easier: no `.only`, no bare or titled `.skip`, no `#[ignore]` without a reason, no deleted test file, no net loss of assertions in a test file that stays. A skip with a condition first (`test.skip(isWindows, "why")`) is allowed.
- No unfinished work: no `todo!()`, `unimplemented!()` or "not implemented" throw.
- No secret in the diff.
- Nothing in this file loosened or removed.

## Merge blockers

A PR does not merge while any of these holds.

1. Any red CI check.
2. A reviewer finding backed by a failing test or a repro. Style never blocks.
3. A lowered bar: anything the floor lists.
4. Risky logic with no test, or a change users can see with no e2e test in `app/e2e/`. Risky means the agent loop, tools (shell, files, browser, desktop control), auth, payments, sync, and anything that deletes or overwrites.
5. A secret in the diff.

## Enforced with numbers

| Dimension | Bar | Checked by | Runs at |
| --- | --- | --- | --- |
| Types | `tsc --noEmit` passes | Frontend Lint | CI |
| Unit tests | all pass | Frontend Lint, Sidecar Rust Tests, Cloud API tests | CI |
| Theme contrast | WCAG AA, 4.5:1 text and 3:1 large text, never below `app/src/lib/themes/contrast-baseline.json` | `npm test` | CI |
| Status hues | at least 30 degrees apart on the OKLCH wheel | `npm test` | CI |
| Taste | `taste-lint` passes on changed lines | Frontend Lint | CI |
| Accessibility | no axe violation beyond `app/e2e/a11y-baseline.json` | e2e | CI |
| Rust correctness | no deny-level clippy lint (the correctness group) | Sidecar Rust Tests, Cloud API tests | CI |
| New dependencies | no high or critical vulnerability added by the PR | Guards | CI, pull requests |
| Secrets | none in the PR's commits | Guards | CI, pull requests |
| Floor | `scripts/floor-guard.mjs` passes | Guards | CI, pull requests |

## Measured, not yet enforced

Counts from 2026-12-10, so a later change can be compared with them.

- Clippy warnings: 125 in the sidecar, 14 in the cloud API. Don't add new ones.
- Formatting: most Rust files aren't `rustfmt`-formatted. Style never blocks, so there is no check. Don't reformat files you aren't otherwise changing.
- `npm audit` in `app/`: 2 high in production dependencies, 7 high and 3 critical counting dev tools.

## Exceptions

Only the owner adds a row.

| ID | Rule | Where | Why | Review by |
| --- | --- | --- | --- | --- |
