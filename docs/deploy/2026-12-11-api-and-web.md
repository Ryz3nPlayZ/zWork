# Deploy 2026-12-11: cloud API + web app (PRs 329, 312, 332, 334, 336, 340)

Zemu said yes to production for the QA-reviewed PRs on 2026-12-11 ("just go ahead and deploy it").
Run this from the Mac, where the ssh key lives. The easiest way: open Claude
Code in the zWork checkout and say "run docs/deploy/2026-12-11-api-and-web.md".
The full procedure and its gotchas are in
`docs/handoff-notes/prod-vm-deploy-procedure.md`.

## What ships

| Target | Commit | Contents |
| --- | --- | --- |
| API (`axum_api`) | `f3e950c` (main after PR 340) | 329 free months of Pro (admin route), 312 free plan on OpenRouter free models, 332 team models behind an access code, 334 error reports (new `error_reports.rs`), 340 the `zwork-free` model id |
| Web app (app.tryzwork.app) | `f3e950c` | The app side of 332, 334, 336 and 340. The owner said deploy everything QA reviewed, so this is plain main. The API must go first: the app lists zWork free, and an old API refuses it |
| Admin-web | nothing | Only its mock changed |

Live now: API = `b11171b` (rollback tag `rollback-20261208`).

## API steps

1. `git fetch origin && git worktree add --detach ../zwork-deploy f3e950c`
2. Diff the VM copies against `b11171b` before overwriting: `api/src/main.rs`,
   `docker-compose.yml`. If the VM differs from b11171b, stop and check.
3. Upload committed content only:
   `cloud-src/api/src/main.rs`, `cloud-src/api/src/error_reports.rs` (new),
   `cloud-src/docker-compose.yml`, plus any other changed file under
   `cloud-src/api/` (`git diff --name-only b11171b f3e950c -- cloud-src`).
   Back up `main.rs` to `main.rs.bak-20261211` first.
4. `.env` on the VM (keys are typed there, never in chat or git):
   - nothing is required: the compose defaults are `ROUTER_FREE_MODELS=1`,
     `ROUTER_FREE_PER_USER_DAILY=100`, `LINEAR_TEAM_KEY=THE`.
   - `NVIDIA_API_KEY`: team models. Empty means they don't show.
   - `LINEAR_API_KEY`: error reports go to Linear. Empty means they're only
     stored in the database. Leave it empty until you've decided whether
     error reports are on by default (the privacy policy question).
5. Tag the rollback: `docker tag cloud-axum_api:latest cloud-axum_api:rollback-20261211`.
6. Build with nohup into `/tmp/axum_build.log`. Wait for `Built` in the log.
7. Smoke-test: run a throwaway container `zwork_api_smoke` on `127.0.0.1:18083`
   with a random `ZWORK_GATEWAY_TOKEN`. `/health` → 200 and
   `/api/admin/metrics/jobs` → 401. Then `docker rm -f zwork_api_smoke`.
8. Swap: `sudo docker compose up -d --no-deps axum_api`, then repeat the step 7
   probes on the live host. Check the logs for the `error_kinds` table being
   created (`ensure_table` adds the `installs` column if it's missing).

Rollback: `docker tag cloud-axum_api:rollback-20261211 cloud-axum_api:latest`
then `up -d --no-deps axum_api`, and restore `main.rs.bak-20261211`.

## Web app steps

1. In the `../zwork-deploy` worktree (f3e950c), link `app/node_modules`, then
   run `cd app && npx vite build`.
2. Back up `/var/www/app.tryzwork.app` to `~/app.tryzwork.app.bak-20261211`.
3. rsync `dist/` the way `scripts/deploy-app-demo.sh` does, then confirm the
   live `index-*.js` hash matches the local one.

## After

- Remove the worktree: `git worktree remove ../zwork-deploy`.
- Update the "Live API state" line in
  `docs/handoff-notes/prod-vm-deploy-procedure.md` and in COORDINATOR §9.
