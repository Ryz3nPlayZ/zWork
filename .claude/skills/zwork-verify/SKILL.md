---
name: zwork-verify
description: How to prove a zWork change works before handing it back - which checks to run, how to add an end-to-end test for the flow you touched, the real-world cases to try, and how to look at the screenshots. Load before saying a change is done, and whenever you add or change user-facing behavior.
---

# Verify a zWork change

The owner shouldn't have to test what you can test. Hand back a change only
after it passed in the real UI, with the awkward cases tried.

## 1. Run the checks (from `app/`)

```bash
npx tsc --noEmit
npm test                 # unit tests, incl. theme contrast and hues
npm run taste-lint       # taste rules on your changed lines
npm run test:e2e         # real UI + real backend + fake model, with axe scans
```

The e2e run needs the backend binary once:
`cargo build --manifest-path ../sidecar-rust/Cargo.toml --bin rwork-backend`,
then a browser: `npx playwright install chromium`. It starts its own backend
on port 8799 and Vite on 1499, so it never touches the owner's app on 8787.
Full guide: `docs/TESTING.md`.

Backend changes: `cargo test` in `sidecar-rust/`.

## 2. Add or extend an e2e test for what you changed

Tests live in `app/e2e/*.e2e.ts` and read like what a person does:
`openApp`, `send`, `waitForTurnEnd`, `seedHistory`, `shot`,
`expectInsideViewport` from `e2e/helpers.ts`. Prefer roles and labels
(`getByRole("button", { name })`) over CSS classes. Wait for what a person
would see, never a fixed sleep: the app has real timing gaps (the model list
loads after the composer, the start page fades out over 0.3 s).

The fake model (`e2e/fake-model.mjs`) answers by marker: `[e2e:tool]` runs the
bash tool, `[e2e:file]` writes a file, `[e2e:long]` returns long markdown.
Add a marker there when your flow needs a new kind of model behavior (for
example another tool), and keep its replies deterministic.

Accessibility runs on the main screens in `e2e/a11y.e2e.ts`. Add your screen
there if it's new. New violations fail; the baseline only shrinks.

## 3. Real-world cases to try

Pick the ones that apply to the flow you touched and put the important ones in
the test:

- **Window**: a short window (~1100×560) and a wide one; menus near the top and
  bottom edge stay on screen.
- **Theme**: light and dark; one non-default color scheme.
- **Content**: very long text and names, a long unbroken word or URL, empty
  state, one item, 50+ items, non-English text.
- **Timing**: double-click, clicking again while it's working, Stop mid-reply,
  a slow reply, sending while a reply is still streaming.
- **Engine**: backend unreachable (route `/api/**` to abort), then back.
- **Files**: attach once (exactly one chip), attach the same file twice,
  remove, a big file, an image.
- **Keyboard**: Tab order, Esc closes, Enter submits, focus returns.
- **Persistence**: reload the window; restart keeps the setting.

## 4. Look at it

After `npm run test:e2e`, run `npx playwright show-report` and look at the
screenshots each test attaches. In CI they're in the `e2e-report` artifact of
the "User flows" job. Check them against the `zwork-taste` checklist: tokens,
curves, nested radii, contrast, nothing cut off.

## 5. Report

Say what you checked and how (which tests, which cases). Then three short
lines: what you didn't do, what you couldn't verify, the risks.
