# Testing zWork

Fast checks that run on every pull request, and how to run and extend them.
Agents: the short version is in [CLAUDE.md](../CLAUDE.md) and the
`zwork-verify` skill.

## What runs on a pull request

| Check | CI job | What it covers | Time |
| --- | --- | --- | --- |
| Types | Frontend Lint | `tsc --noEmit` | ~20 s |
| Unit tests | Frontend Lint | Every color scheme: text contrast (WCAG AA) and status hues at least 30° apart on the OKLCH wheel | ~1 s |
| Taste lint | Frontend Lint | Lines the PR adds in `app/src`: raw colors, `text-white`/`bg-black`, `transition-all`, linear or ease-in motion, `window.confirm`, huge z-index | ~1 s |
| User flows | User flows (e2e + accessibility) | Real UI in Chromium against the real backend and a fake model (below) | ~2.5 min with the Rust cache, ~3.5 min cold. The 15 tests themselves take about 1 min |
| Claude review | Claude review | Inline review comments, CLAUDE.md and taste rules included. Off until the `CLAUDE_CODE_OAUTH_TOKEN` secret exists | ~2-5 min |

The user-flow job runs in parallel with the existing jobs, and the Windows
jobs already take longer, so a PR doesn't wait noticeably longer overall.
CI retries a failed user-flow test once and reports it as flaky if the retry
passes. A flaky test is a bug to fix, not to ignore.

## User flows (end-to-end)

Config: [app/playwright.config.ts](../app/playwright.config.ts). Tests:
`app/e2e/*.e2e.ts`.

How it works: `app/e2e/engine.mjs` starts the real backend (`rwork-backend`)
in a throwaway home folder on port 8799, pointed at
[app/e2e/fake-model.mjs](../app/e2e/fake-model.mjs), an OpenAI-compatible
server that streams fixed answers. Vite serves the app on port 1499 in
browser mode (no sign-in, no onboarding). Nothing touches real models, keys,
chats, or the app running on 8787.

What the tests cover:

- Send a message, see the streamed reply, composer ready again.
- A message sent right after launch, before the model list has loaded, still
  goes to the selected model.
- Right after a send from the start page, a click on the chat's composer
  reaches it, and the fading start page can't take clicks or focus.
- A tool call (bash) runs, its result goes back to the model, the final answer
  shows, and the step list opens.
- A file the agent writes shows as a file chip.
- A long answer (heading, list, table, code) renders without sideways scroll.
- Settings → Appearance → Dark applies and survives a reload.
- The engine becomes unreachable: the offline banner shows within 5 seconds,
  then clears by itself when the engine is back. The CI log prints how long each takes
  (`offline: banner after …`), since that is what a person waits through.
- The model menu stays fully on screen, on the start page and in a chat, in a
  normal and a short window.
- Attaching one image shows exactly one attachment.
- Accessibility (axe-core, WCAG 2.2 AA rules) on the start page, a chat and
  Settings, in light and dark.

Every test attaches screenshots. Locally: `npx playwright show-report`. In CI:
download the `e2e-report` artifact from the run.

### Run it locally

```bash
cargo build --manifest-path sidecar-rust/Cargo.toml --bin rwork-backend
cd app
npm ci
npx playwright install chromium
npm run test:e2e                 # all
npx playwright test chat         # one file
npx playwright test --ui         # watch it run
```

`ZWORK_BACKEND_BIN` points at another backend build;
`E2E_BACKEND_PORT` and `E2E_VITE_PORT` change the ports.

### Add a test

- Write it the way a person uses the app, with the helpers in
  `app/e2e/helpers.ts` (`openApp`, `send`, `waitForTurnEnd`, `seedHistory`,
  `shot`, `expectInsideViewport`) and role or label locators.
- Wait for what a person would see, never a fixed sleep. `openApp` waits
  until the model picker shows the test model; `waitForTurnEnd` waits until
  the reply is done and the start page has faded out.
- When a test fails in CI, the log shows the page's text and console errors
  at the moment it failed, so you rarely need the artifact.
- Need the model to do something new (another tool, an error)? Add a marker to
  `fake-model.mjs`. Answers stay fixed so runs are repeatable.
- Cover the awkward case, not only the happy path: short window, long text,
  dark theme, offline, a second click.

## Baselines (ratchets)

Two checks started with known problems recorded, so they could land green:

- `app/src/lib/themes/contrast-baseline.json`: color pairs and hue pairs
  that already failed. A new failing pair fails CI. When you fix one, CI
  fails until you shrink the file:
  `UPDATE_BASELINE=1 npx vitest run src/lib/themes/contrast.test.ts`.
- `app/e2e/a11y-baseline.json`: axe violations per screen, counted per rule
  and per kind of element (repeated rows like the chat list count once).
  Each scan starts with one earlier chat, so the numbers don't depend on
  test order. The CI log prints the counts for every screen. More than the
  baseline fails. Refresh after fixes with
  `UPDATE_BASELINE=1 npx playwright test a11y`.

Never grow a baseline to make a PR pass without saying why in the PR.

## Older checks

The rest of CI (sidecar tests on Linux and Windows, the Windows smoke test,
cloud API tests, Tauri check, docs links) is unchanged. The manual release
checklist is [QA-CHECKLIST.md](QA-CHECKLIST.md).
