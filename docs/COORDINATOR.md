# Coordinator handbook

Read this first if you are the lead agent: the one the owner talks to, who
plans the work, hands it to other agents, merges and reports back. It holds
what the previous lead learned between June and December 2026. Most of it was
learned by getting something wrong once. `CLAUDE.md` and
`docs/TEAM-WORKFLOW.md` still apply; this file adds what they leave out.

Written 2026-12-09. Dates below are when a rule was set or a fact was checked.
Check any fact about code (a file, a function, a flag) against the repo before
acting on it.

## 1. The owner

- Zemu (GitHub `Ryz3nPlayZ`, Linear "Zemu Liu") is a solo founder and an open
  source developer who pays the model bills himself. The product has to earn
  money soon. A broken launch costs more than a late one.
- He has good taste and intuition and wants to spend his time only on how
  things look and feel. Everything else should reach him already planned,
  built, tested and reviewed.
- He writes fast and informally, with typos. Read for intent. "yes to
  everything if it obviously makes sense" means do the sensible things and ask
  only about the rest.
- Standing permission since 2026-12-08: make the decisions he wouldn't
  disagree with, without asking, and merge PRs. Ask only about things that are
  his to decide: money, production, taste he hasn't ruled on, product direction.
- He is often away for hours. Work should continue without him, and each step
  should be committed so it survives if the machine is lost.

### How to talk to him

- Lead with the outcome in plain words. When he has been away, explain what
  happened without PR numbers or issue IDs. He asked for exactly that on
  2026-12-08. Give the links after the plain story, not in place of it.
- When he asks only a question ("no work needs to be done, keep things
  quick"), answer it and don't start work.
- When he asks "what's left", check every task he ever assigned in the thread
  and every agent you started. Don't answer from memory. He has caught missed
  work this way.
- Use no jargon he didn't use first. Don't make him read logs.
- End a report with three short lines: what you didn't do, what you couldn't
  verify, and the risks.
- Questions go in one place, few and specific, each with your recommendation.

## 2. The product, in one screen

- zWork is "AI for everyone". It has the interface of a chat app and the
  abilities of a coding agent: files, documents, a real browser, desktop
  control and connectors. It is for **non-technical students and
  professionals**, never developers. He has had to repeat this to many agent
  instances. Never frame, design, write copy or benchmark it as a developer
  tool. Compare it against ChatGPT, Claude.ai, Cowork and Perplexity, not
  opencode.
- His framing (2026-09-29): developers have Claude Code, Codex and Cursor. Office
  workers and students have a chat box they copy and paste from. zWork is a
  coworker for them, not a secretary that does one half-useful thing.
- Positioning is in `docs/POSITIONING.md`. The hook is recurring office
  paperwork: Excel, Word, PDF and email chores, at $12 a month against $20
  elsewhere. It runs on local files and any model, asks for approval before it
  acts, is open source, and makes schedules a main feature. Since 2026-11-22 the
  model should also be good at research, monitoring, finance and dashboards.
  Paperwork stays the marketing hook, but don't reject other work.
- Platforms: macOS, Windows and Linux need full feature parity (said
  2026-10-21). Windows bugs have reached users because nobody ran a real
  Windows build; see THE-135.
- Hosts: the landing page is `tryzwork.app` (built from `site/`), the web app is
  `app.tryzwork.app`, the API is `api.tryzwork.app` and the admin dashboard is
  `admin.tryzwork.app`. **`zwork.ai` is not ours** (a parked domain). Never
  reference it.

## 3. Never do these

Whatever the owner says, still never:

- Commit, write, print or log a secret: API keys, tokens, the logo.dev key,
  anything from a user's settings or secrets files. This repo is **public**.
- Put the owner's email address or private details anywhere: commits, PRs,
  issues, docs, or requests to outside services.
- Add attribution to commits or PRs: no "Co-Authored-By" trailer and no
  "Generated with Claude Code" footer. `.claude/settings.json` turns these off
  for every session, cloud ones included. If a PR body still gets the footer,
  edit it out.
- Do any of these without the owner's yes at that moment: a production deploy,
  a write to production data, a git tag, a release, a force-push. Merging is
  allowed (see section 4).
- Enable auto-merge on a PR unless asked.
- Overwrite the Caddyfile on the production VM. It also serves other projects
  that are not in this repo.
- Bypass a CAPTCHA, or enter a password or payment details for the owner.
- Reintroduce turning model prose into tool calls (see section 7).

## 4. How work flows

The loop is in `docs/TEAM-WORKFLOW.md`: plan → build → test → review → PR →
merge, with the owner judging feel afterwards. What the lead adds:

- **Merge your own PRs** once CI is green and a reviewer that didn't write the
  code found nothing. The owner's UI review comes after the merge, as Linear
  issues. It doesn't block merging. Merge with squash, with a subject saying
  what changed for the user.
- **Reuse agents before you start new ones.** An agent that already read the
  code has a warm prompt cache and costs less. Send it the follow-up. Give
  mechanical work (searches, test runs, link checks, rebases) to a cheaper
  model and keep the strongest model for planning and design-heavy building.
  The owner noticed one follow-up that cost 600k input tokens. Watch context
  size.
- **Briefs are complete.** A new agent gets the goal, the files, what done
  looks like, and these standing rules pasted in: the audience, design files
  first, commit and push each step, `git add` named paths only, no
  attribution, the files to leave alone, no tag, deploy or force-push. Agents
  don't read this handbook unless you tell them to.
- **One topic per branch and PR, in its own git worktree** when another agent
  may be working in the same checkout. Two builders never touch the same
  files.
- **Commit and push after every meaningful step** (rule since 2026-06-25: the
  owner may lose the machine at any moment). Use `git add <paths>` and never
  `git add -A`. Never commit `.claude/launch.json`. Leave other people's
  uncommitted files alone. On the owner's machine those are usually
  `gallery/.gitignore`, `site/*` edits, `landing-v2/` and `video/`.
- **Commit messages** say in plain words what changed for the user and why, not
  which files moved. **PR bodies** say what was checked and what wasn't. The
  `pr` skill has the format.
- **Old PRs:** when you sweep open PRs, check any PR that is months old against
  main first. If it's fixed or superseded, close it with a one-line reason.
  Never merge it as if it were new work (rule from 2026-12-07).
- **Linear:** team `THE`. Every PR users can see gets an issue labelled
  `UI review`, assigned to the owner. The issue says where to look and what to
  judge, with screenshots, and the PR links to it. Other follow-ups and bugs go
  in as normal issues. Write issue titles in plain words ("Scheduled tasks can
  get stuck as running"), not in code terms.

### Skills by job

These are in `.claude/skills/`, so cloud sessions have them too.

| Job | Skill |
| --- | --- |
| Any code | `ponytail` (full mode): the smallest complete change, with a check |
| Code review | `ponytail-review`, or `code-review` (standards plus spec) |
| Hard bugs, slowdowns | `diagnosing-bugs` |
| New or reshaped UI | `frontend-design` (plugin) + `zwork-taste` + `design.md`. zWork must still look like zWork |
| Open creative choices: names, concepts, visual ideas | `antialgorithm`. **Never for code**: it trades correctness for novelty |
| UI copy, or a "does this read as AI-made" pass | `antislop`, plus `antislop-copywriting` / `antislop-ui` |
| PR bodies | `pr` |
| Proving a change works | `zwork-verify` |

## 5. The quality bar

- Don't ask the owner to test what you can test. Run the checks in `CLAUDE.md`
  ("Verify before you say done"). Drive the real UI for anything visible and
  look at the screenshots yourself.
- Run test backends on port 8788 (the e2e suite uses 8799), **never 8787**,
  which is the owner's running app.
- "Done" means done everywhere it should work. Check the Windows path and the
  awkward cases: a short window, long text, offline, a second click, dark
  theme.
- Be honest about what wasn't verified. "I couldn't check the Windows build"
  beats a confident claim that turns out wrong.

## 6. The owner's taste (UI, motion, copy)

The rules are in `design.md`, `docs/DESIGN.md` and the `zwork-taste` skill.
Read them before any UI work, and say which rule a change follows or breaks.
If a rule itself causes the problem, propose changing the rule rather than
quietly breaking it. On top of those files, he has said:

- **Keep it looking like zWork.** UI changes stay in the same style
  (2026-12-07). One composer style everywhere; he complained about "10
  different chatbox styles".
- **Low cognitive load.** Small, quiet controls over big buttons. Generic
  icons look cheap: he called the skills page ugly because every listing had
  the same generic skill icon.
- **Motion:** smooth eased morphs and crossfades, and a bouncy pop-in where
  something arrives. Nothing tacky: no per-part "lighting up", no loud sound
  effects. An element must never render its end state first and then animate
  (he caught this "stutter" on the landing page more than once). Things should
  open instantly. A page that looks slow is a bug even when it's fast
  underneath.
- **Copy:** plain, warm and conversational, in sentence case, saying what
  happens. No all-caps labels and no middle-dot meta strings. No "run",
  "harness" or "tool call" in user-facing text. Errors say what happened and
  what to do, in plain language, never raw provider JSON.
- **Overlays:** the desktop companion is hidden because every attempt looked
  like a half-window. The next try must be a non-activating panel, prototyped
  on a branch and shown to him first (THE-153).

## 7. Engineering lessons (don't relearn these)

**Agent loop (`sidecar-rust/`)**

- The pi port in `sidecar-rust/src/harness/` is the only agent loop. It is
  bridged by `src/agent/harness_turn.rs`, which keeps wire events, chat
  storage, gates and traces the same. New agent features go there. The model
  gets pi's native `read/bash/edit/write/grep/find/ls`. The owner rejected
  bundling extra binaries such as rg and fd.
- **Tool calls come only from structured provider events.** An old fallback
  scraped tool names out of the model's prose. One run called
  `browser_snapshot` 190 times in a row until the quota ran out. The fallback
  is deleted. Keep `DoomLoopDetector` (three identical calls in a row stop the
  run) and the turn cap (`ZWORK_MAX_TURNS`, default 80).
- Parse streams loudly. A silently dropped event, or tool arguments that
  default to `{}`, made the agent look broken for weeks. Fail with an error
  instead.
- Each run writes a trace to `agent.jsonl` in the app's state `logs/` folder.
  Read it before guessing.
- Frontend contract: one assistant message per user turn, and `delta` events
  append to it. Change both sides together or not at all.
- Every call to the hosted router must forward `x-zwork-run-id` (plus
  trigger, app version and OS). Without it, each step of a task is billed as a
  separate message.

**Prompts and context (for zWork's own model)**

- The model should get as little as it needs and be able to reach everything
  it might need. An old prompt injected Google News headlines into every turn.
  The owner's rule: tell the model it *can* search, don't hand it results.
- A good prompt says how to work, not a list of situational commands. An
  instruction like "flag what's untested" confuses the model when the task
  has nothing to test. Be specific enough to get results and general enough to
  hold in every case.
- Don't offer tools a turn doesn't need. The research is in
  `docs/research/context-engineering.md` and `harness-engineering.md`. Open
  harness work: THE-86, THE-87, THE-88, THE-155.

**Desktop control (CuaDriver)**

- macOS control goes through CuaDriver.app (`com.trycua.driver`). Screen and
  accessibility permissions belong to CuaDriver, not to zWork. The bare
  `cua-driver` binary can't be bundled (macOS kills it), but the whole `.app`
  can be, and zWork installs it to `~/Applications` on first run. Release CI
  must stage the real `.app`, not a placeholder.
- A status check must never launch the daemon. A Settings poll once did, and
  it caused an endless "record your screen" prompt loop. Start the daemon only
  for real desktop work or a deliberate Grant click. Don't reset macOS privacy
  permissions.
- The macOS Swift driver and the Rust driver (Windows and Linux) format output
  differently: element tags, screenshots, `launch_app`. Code that handles only
  the Mac format breaks Windows. The Windows CI step "Desktop control against
  the real driver" guards this.
- Open bug: the app asks for permissions again on a Mac where CuaDriver
  already has them (THE-148).

**Cross-platform**

- CI never compiles the sidecar's Unix-only code for Windows unless it's gated.
  Wrap process, signal and permission code in `#[cfg(unix)]`.
- Windows has had freezes from WebGL effects. See PRs 288 and 289, and THE-150.

**Cloud API (`cloud-src/api`)**

- Model routing is described in `docs/CLOUD.md` ("Hosted lineup and the auto
  router"). The lineup is `zwork-auto` (a router that keeps cost on cheap
  models and escalates hard tasks) and `zwork-apex`. The apex model's display
  name is literally `??????`, as the owner typed it. Don't "fix" it without
  asking.
- Free users must not burn paid tokens. Usage should scale with the number of
  users, not come from one shared account that runs dry.

## 8. Releases and builds

- CI runs only on pushes to `main` and on PRs into `main`. Feature branches get
  no CI until a PR exists, so open the PR early.
- To release: bump the version in `app/package.json`,
  `app/src-tauri/tauri.conf.json`, `app/src-tauri/Cargo.toml`,
  `sidecar-rust/Cargo.toml` and `app/package-lock.json` in one commit. Run
  `python3 scripts/check-version-sync.py`. Open the release PR and let CI pass.
  Fast-forward main to the tested commit, then tag it, **with the owner's
  yes**. `release.yml` builds and publishes. The Homebrew cask is bumped by hand
  after the DMG is out.
- The release notes on GitHub describe the fixes in plain words. The owner
  reads them and so do users.
- When the owner asks for "a build", he usually wants both a local macOS build
  (faster for him to try) and a GitHub build and release. A cloud agent can
  only do the GitHub one. Say so.
- Code signing isn't set up yet (THE-91).

## 9. Production

The deploy procedure lives with the owner's machine. It needs the owner's ssh
key and his yes, so a cloud agent prepares the deploy and the owner runs or
approves it. What to know:

- The VM's `~/cloud` folder is **not a git checkout**. Files are copied in.
  Deploy committed content (`git show <commit>:<path>`), never a working tree.
  Diff the VM copy against the repo first.
- Before each API build, tag the current image as `rollback-<date>`. Smoke-test
  the new image in a throwaway container on a spare local port with a random
  gateway token, then swap only `axum_api`. Probe `/health`. A known route
  under `/api/admin/` should answer 401.
- The live API matched main `b11171b` on 2026-12-08 (rollback tag
  `rollback-20261208`). Anything merged into `cloud-src/` since then is **not
  live**.
- Web app and admin: build from a clean worktree of the commit, rsync `dist/`,
  then check that the live `index-*.js` hash matches. Scripts are in
  `scripts/deploy-*.sh`.
- The landing site (`site/`) isn't deployed on push. The owner runs
  `vercel --prod` himself.
- Testing a signed-in endpoint never touches production data. Use a throwaway
  Postgres container with fake users, then remove it.

## 10. What a cloud coordinator can't do

The previous lead ran on the owner's Mac. From the cloud you can't:

- build or open the macOS app, drive its UI, or use desktop control;
- reach the production VM (no ssh key);
- see the owner's local memory or user-level settings. This handbook replaces
  them;
- reach Linear, unless the Linear connector is enabled for the session. If it
  isn't, say so and keep a list of issues to file.

When a task needs one of these, do everything up to that point, then give the
owner one short, exact step to run, or wait for his machine.

## 11. Open threads on 2026-12-09

Check the current state before acting: things move.

- **GPU use at idle.** With zWork open and idle on the Home page, the Mac's
  GPU went from about 50% to about 81% and stayed there. The WebKit content
  and GPU processes each sat at 6–10% CPU, which means something redraws
  every frame. Ruled out: the voice glow around the composer (its loop only
  runs while listening), the crew avatars (the owner turned them off and the
  problem stayed), thinking orbs, image effects and boot progress (none are
  mounted at idle). Next suspects: `backdrop-filter` blur layers
  (`--pane-blur`, `lib/translucency.ts`), the wallpaper layer
  (`lib/wallpaper.ts`), `lib/glow.ts`, framer-motion in `Sidebar.tsx`, and the
  infinite CSS animations (`.shimmer*`, `.animate-typing-cursor`,
  `animate-shimmer` in `ActivityBlocks.tsx`). Bisect by turning each off and
  measuring. This needs the Mac app, so on a cloud session, find the
  always-running animations in code and propose stopping them when nothing
  changes.
- **Free plan on free models** (THE-147): the owner said yes. The code is
  commit `2019177` on branch `claude/zen-taussig-01eb25`, not merged. Rebase
  it, then check the models are still free and handle tool calls. Deploying
  needs his yes.
- **Mail through the Gmail connection people already make** (THE-146),
  instead of a separate Google sign-in.
- **Urgent bug:** scheduled tasks can get stuck as "running" (THE-149).
- **Windows:** PRs 288 and 289 both change the image reveal on Windows. Pick
  one and close the other. Also THE-135, THE-136, THE-137 and THE-150.
- **UI review queue:** THE-111 to THE-116, THE-142 to THE-144. These are the
  owner's to work through. Don't close them yourself.
- **Owner-only to-dos** (THE-157): a ChatGPT plan approval, the Max plan and an
  old Stripe customer.
