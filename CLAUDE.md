# zWork: notes for coding agents

zWork is "AI for everyone": the interface of a chat app with the abilities of a
coding agent (tools, files, documents, browser control) for people who are not
developers. Never frame it as a developer tool in UI copy.

The owner reviews outcomes, not transcripts. Your job is to hand back work that
is already checked: tested in the real UI, consistent with the design system,
and honest about what you didn't verify.

If you are the lead agent (the one the owner talks to, who hands work to other
agents and merges), read `docs/COORDINATOR.md` before anything else.

## Map

| Path | What |
| --- | --- |
| `app/` | Desktop app: Tauri v2 + React 18 + Vite + Tailwind 3. UI in `app/src/components`, state in `app/src/lib/store.ts`, backend calls in `app/src/lib/api.ts` |
| `app/src/index.css`, `app/tailwind.config.js` | Design tokens (source of truth) and the house easing curves |
| `app/src/lib/themes/` | Color schemes (Parchment is the default) |
| `sidecar-rust/` | Local backend `rwork-backend`: agent loop, tools, SSE chat on `/api/chat/stream` |
| `cloud-src/`, `admin-web/` | Cloud API and admin dashboard |
| `zwork-rs/` | Native GPUI port (on the `gpui` branch). QA it with the `zwork-native-verify` skill, not Playwright |
| `design.md` | The locked design system. Read it before any UI change |
| `docs/` | Architecture, codemaps, QA checklist (`docs/QA-CHECKLIST.md`), testing (`docs/TESTING.md`) |

## Before UI work

1. Read `design.md` (and `docs/DESIGN.md` for history).
2. Load the `zwork-taste` skill (`.claude/skills/zwork-taste`). It holds the
   taste rules the owner keeps correcting by hand: easing curves, nested
   corner radii, contrast, hue spacing, tokens. For a wider pass, also load
   `web-interface-guidelines`.
3. Reuse what exists: `components/page/Page.tsx` (PageShell, Button, ListRow,
   Card, EmptyState), `IconButton`, `useConfirm()`, `GlideGroup`.

## Hard rules (taste lint and review enforce these)

- Colors come from tokens (`paper`, `ink`, `line`, `accent`, `success`...).
  No raw hex/rgb in classNames, no `text-white`/`bg-black`. On `bg-ink` use
  `text-paper`.
- Motion uses the house curves: `ease-smooth` (reveals, layout, panels) or
  `ease-snap` (menus, popovers). Never `linear` for UI movement, never
  `ease-in` for something appearing, never `transition-all`.
- Nested rounded corners: inner radius = outer radius − the gap between them.
- Text meets WCAG AA (4.5:1, 3:1 for large text and UI parts) in light and
  dark. Status colors stay at least 30° apart on the OKLCH hue wheel.
- Menus and popovers stay fully on screen at any window size and position.
- Destructive actions use `useConfirm()`, never `window.confirm`.

## Verify before you say done

Run from `app/`:

```bash
npx tsc --noEmit          # types
npm test                  # unit tests (theme contrast and hues)
npm run taste-lint        # taste rules on the lines you changed
npm run test:e2e          # real UI flows + accessibility (needs the backend built, see docs/TESTING.md)
```

- A user-facing change gets an e2e test in `app/e2e/` for the flow it touches,
  including the awkward real-world case (short window, long text, offline,
  second click, dark theme). The `zwork-verify` skill has the checklist.
- UI changes: look at the screenshots the e2e run saves
  (`npx playwright show-report`) before you call it done.
- Don't ask the owner to test something you can test.

## Working rules (from the owner)

- Commit and push after each meaningful step. `git add` specific paths only;
  never `git add -A`.
- Leave other people's uncommitted files alone. Never commit `.claude/launch.json`.
- No tag, release, force-push, deploy or production-data write without an
  explicit yes. Merging a PR is fine once CI is green and a reviewer who didn't
  write it found nothing.
- No attribution in commits or PRs: no co-author trailer, no "Generated with"
  footer. Run `scripts/check-version-sync.py` before tagging.
- Test against a backend on port 8788 (or the e2e default 8799), never 8787:
  that's the owner's running app.
- Never commit, write or log secrets (API keys, the logo.dev key, tokens).
- Use a separate git worktree for PR work when another session may be active.
- Don't start the CuaDriver daemon unless the task needs it.

## How the team works (agents build, the owner judges feel)

One lead agent coordinates; subagents plan, build, test and review; the owner
does the last pass on UI and how it feels. The full loop is in
`docs/TEAM-WORKFLOW.md`. In short:

- **Reuse agents.** Send follow-up work to the agent or session that already
  has the context (and a warm prompt cache) before starting a new one.
- **Skills by job:**
  - Writing or changing code: `ponytail` (smallest complete change, with a check).
  - Designing new screens or reshaping existing ones: `frontend-design` plus the
    house `zwork-taste` rules; zWork must still look like zWork.
  - Open creative choices (names, copy, concepts, visual ideas): `antialgorithm`.
    Not for code: it trades correctness for novelty.
  - Copy and UI text, or a final "does this read as generic AI" pass: `antislop`
    (with `antislop-copywriting` / `antislop-ui` as fits).
- **UI goes to the owner.** Every PR that changes what users see gets a Linear
  issue in team `THE`, assigned to the owner, labelled `UI review`, with the PR
  link, what changed, where to look, and screenshots if taken. The PR body
  links the issue.
- **Leave a trail in git.** One topic per branch and PR; commit messages say
  what changed for the user and why; PR bodies say what was checked and what
  wasn't.

## Reporting back

Lead with the outcome. End with three short lines: what you didn't do, what
you couldn't verify, and the risks.
