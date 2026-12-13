# Handoff: cloud deploy and read-only checks, 12–13 December 2026

## The task, as given

Read `docs/handoff-notes/prod-vm-deploy-procedure.md`. Work in a clean copy of main, and leave the
owner's `feat/browser-sidebar` folder alone. First diff the server read-only and report. After a yes,
tag the rollback, build, smoke-test in a throwaway container, swap and probe `/health`. Never
overwrite the server Caddyfile or print keys. If anything looks wrong, roll back and stop.
Separately, look into THE-150 (logs) and run the test THE-125 describes.

## Where it stands

| Thing | State, checked 13 December after the last deploy |
|---|---|
| API | Live, `origin/main` 043d2ba, image `ce7421135817`. `/health` 200, no restarts, no panics or errors in 24 h of logs |
| Admin dashboard | Live, built from main e167d27 (`index-DwTgvV8-.js`). Owner confirmed it |
| Cloud code since the deploy | No `cloud-src` changes on main, so no API redeploy is due |
| App release | Still v0.8.1 (11 December). Main is 87 commits ahead. No new build or tag was made |

## What happened

1. **Server diff, read-only.** The server ran main b11171b from 8 December. To change: `main.rs` and
   `admin_insights.rs`, three new files (`client_ip.rs`, `error_reports.rs`, `http_body.rs`) and
   `docker-compose.yml` (the server copy dated from 9 August). Database: only new tables and columns.
   Nothing tagged the live image, so it was tagged before the build.
2. **API deploy,** after the owner's go-ahead. Tagged `rollback-20261212` (= `3849b9754161`), backed up
   each replaced file, uploaded committed files and compared checksums, built, smoke-tested on port
   18082 (`/health` 200, admin routes 200 with a test token and 401 without, no panics), swapped.
3. **Free plan.** It now runs on free models first. A chat against a throwaway database was answered
   by a free Nemotron model. `ROUTER_FREE_MODELS=0` turns this off.
4. **First dashboard deploy broke admin sign-in** ("Couldn't reach `https://api.tryzwork.app`."). A clean
   checkout had no `admin-web/.env`, so the build called the API host directly and the browser blocked
   it. The check had only confirmed that the sign-in page rendered. The old dashboard was restored.
   No password was changed.
5. **Fix:** [PR 447](https://github.com/Ryz3nPlayZ/zWork/pull/447) sets the empty API base in
   `vite.config.ts`. All checks passed (the Copilot review could not run: quota). Merged as e167d27.
6. **Dashboard redeployed** from a clean copy of e167d27. All six live files matched the local build.
   From the page itself, an empty sign-in request returned 422 and a signed-out admin request 401.

New in the dashboard (all three already work with app v0.8.1):

- Users tab, "Make team code": single-use, shown once. Team access can be removed there too.
- Users tab, click a user, "Free months of Pro".
- Health tab, "Errors from the app".

Team codes and free months change real accounts.

## Rollback

- API, in `~/cloud` on the server: `sudo docker tag cloud-axum_api:rollback-20261212 cloud-axum_api:latest`,
  then `sudo docker compose up -d --no-deps axum_api`. Restore `api/src/main.rs`,
  `api/src/admin_insights.rs` and `docker-compose.yml` from their `.bak-20261212` copies so the next
  build matches.
- Dashboard: the previous one (10 October build) is in `~/admin.tryzwork.app.bak-20261212`.

## THE-150: what force-closed the backend

zWork itself. Both kills (7 December 17:01 UTC and 8 December 04:16 UTC) coincide with the app quitting
normally and relaunching, and the app force-stops its backend when it quits. No sign of a crash or of
macOS ending it for memory. The app file had changed each time, which looks like a new build being
installed, but the logs do not show what triggered the quits. Five later stops in
`~/Library/Application Support/zWork/backend.log` (9 and 11 December) also line up with app quits.
The logging from PR 350 is not in v0.8.1; the next release will record why each stop happens.

The issue is marked Done. Its 50-turn memory measurement and 2-hour soak were **not** run.

## THE-125: the memory engine on macOS

ai-memory v3.7.5, sandboxed, made-up data. Full table and settings:
`docs/research/memory-engine-spike.md` on branch `spike/memory-engine-mac` (no PR).

- Passed: start, stop, force kill and restart; folder names with spaces and non-English letters;
  500-fact search at about 1 ms (the test data flatters it); access control; about 63 MB idle.
- Passed only with changed settings: no downloads or scheduled jobs. A local folder rescan still runs
  every 5 minutes.
- Partial: deleted text leaves the database after `compact`, but stays in git history unless the whole
  history is removed.
- Weak: 1 of 4 reworded questions found the right note.
- **Not tested: Windows and antivirus**, which decide go or no-go. An
  [upstream report](https://github.com/akitaonrails/ai-memory/issues/2772) says Windows Smart App
  Control blocks the unsigned build.

Recommendation: decide after a run on a real Windows machine.

## Open

- `LINEAR_API_KEY` is not set on the server: app error reports are stored but open no Linear issues.
- `NVIDIA_API_KEY` is not set: the NVIDIA route and team-only models do not work.
- The `admin-web` build reports 8 vulnerable dependencies (4 moderate, 4 high). Not fixed.
- These server files also differ from main and were not deployed: `auth/index.ts`, the auth
  `entrypoint.sh`, `db/schema.sql`. The Caddyfile differs on purpose (it serves other sites).
- The screens behind admin sign-in were not checked by the agent.
- The THE-150 and THE-125 results above are not yet written on either issue.
- Open pull requests: 288 and 308.
- [coordinator-latest.md](coordinator-latest.md) is from 10 December and partly out of date (for
  example, the free-plan work it lists as needing a fix is now merged and live).

## Owner rules that applied

Deploys, tags, releases and money need a yes each time. Do not touch the owner's uncommitted files.
No secrets in the repo (it is public). No attribution lines in commits or pull requests.
