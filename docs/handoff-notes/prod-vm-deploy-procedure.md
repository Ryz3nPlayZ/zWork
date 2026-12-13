---
name: prod-vm-deploy-procedure
description: "How to deploy cloud API/admin-web to the prod VM safely — ~/cloud is not git, VM Caddyfile has other projects, throwaway-container smoke test, rollback tag"
metadata:
  node_type: memory
  type: reference
  modified: 2026-12-08T23:10:58.455Z
---

Prod VM: `./ssh-connect.sh` (the login shell is fish, so wrap commands in `bash -c "..."`). `~/cloud` is **not a git checkout**: files are copied in. Containers: cloud-axum_api-1, cloud-better_auth-1, cloud-caddy-1, cloud-postgres-1. psql: `sudo docker compose exec -T postgres psql -U zwork -d zwork_db`.

**API deploy:**
1. Diff the VM copy against the repo first.
2. Upload committed content with `git show HEAD:path | ./ssh-connect.sh 'cat > ~/cloud/...'`, never the working tree, because other sessions leave uncompilable edits in cloud-src/api/src/main.rs.
3. Run `sudo docker compose build axum_api` (long; the ssh output can cut off, so recheck the image ID afterwards).
4. Smoke-test in a throwaway container: `docker compose run -d --rm --no-deps --name zwork_api_test -p 127.0.0.1:18080:8080 -e ZWORK_GATEWAY_TOKEN=$(openssl rand -hex 24) axum_api`, then curl /api/admin/* with that bearer. This uses no real credentials. Then `docker rm -f`.
5. Swap with `sudo docker compose up -d --no-deps axum_api`.
6. Probe /health (200) and /api/admin/metrics/jobs (401 means the route exists).

**Rollback:** image tag `cloud-axum_api:rollback-20261120` (live Nov 16–20, Oct 21 + Gmail fix; older: rollback-20261116, rollback-20261021, rollback-20261017, rollback-20261009). VM source backup: `~/cloud/api/src/main.rs.bak-20261120`. Tag the current `latest` before each build. The build can drop the ssh session mid-compile while continuing on the VM, so redirect it to /tmp/axum_build.log and poll with `pgrep -f "compose build axum"` (from ssh `bash -c` the pgrep matches its own command line, so check the log tail for `Built` instead). An unknown route returns 500, not 404 (pre-existing fallback).

**Web app (app.tryzwork.app):** `scripts/deploy-app-demo.sh` builds the working tree, which has other sessions' uncommitted edits. Instead, build from a `git worktree add --detach <scratch> HEAD` with app/node_modules symlinked in, then rsync dist/ the same way the script does. Back up first to ~/app.tryzwork.app.bak-<date> on the VM. Verify that the live index-*.js hash matches.

**Admin-web:** `./scripts/deploy-admin-web.sh` (rsync to /var/www/admin.tryzwork.app). Verify by matching the live `assets/index-*.js` hash against the local dist.

**Live API state (2026-11-30, image 823119ce0b66):** live `~/cloud/api/src/` EQUALS commit 103c50c (main after merging PR #186 v0.7.2 release + PR #187 which merged claude/router-accounts-deploy c996758 into main — that deploy branch was never merged before, so this was the first deploy from a single lineage; main.rs md5 3096b2bd, plus new log_reports.rs 5aed811c). Live now has: router/accounts work AND the /api/logs/report endpoint (Send logs, verified live: POST returns a ZW-XXXXXX code). Rollback: tag `rollback-20261130` (= 401f6f495f61, the Nov 26 state) + `main.rs.bak-20261130`; older tags rollback-20261126, rollback-20261125 (22aa2107), -20261121, -20261120, -20261116. A `zwork_api_test` container (up since ~Nov 22, not ours) sits on 18080; use another name/port (e.g. zwork_api_test_logs on 18081) for smoke tests.

**Live API state (2026-12-07, image 05ca68cbe6ce):** image routing, main.rs from commit 16156e6 on branch claude/image-routing-920d5f (PR #198, merged into main 2026-12-07). Rollback: tag `rollback-20261207` (= 823119ce0b66) + `main.rs.bak-20261207`. Known bug in this live build: `exact` pictures 502 (GPT Image Flare only works on OpenRouter /images); fixed and tested in PR #213 (22c0a77, 5a9557a), not yet deployed. No desktop release sends `exact` yet. main also holds ea0d93d (sign-in email check, Stripe second-subscription guard) which is NOT live, so deploying main ships it too.

**Live API state (2026-12-08, image 3849b9754161):** `~/cloud/api/src/` EQUALS origin/main b11171b (main.rs md5 2f9270af): PR #213's exact-picture fix (exact stills via OpenRouter /images) + ea0d93d (verified-email account linking, Stripe second-subscription guard). Rollback: tag `rollback-20261208` (= 05ca68cbe6ce) + `main.rs.bak-20261208`. Exact pictures not generated live after deploy (needs a real user token + costs money); PR #213 had real OpenRouter evidence. Smoke-test port 18082 (container zwork_api_smoke); piping a script AND starting it in one ssh call left it 0 bytes, so upload and run in separate calls.

**Signed-in endpoint smoke test without touching prod data:** run a throwaway postgres container on the compose network plus `compose run` of the API with DATABASE_URL pointed at it (the API creates its schema; app_users needs name), insert fake users + desktop_access_tokens, remove with `docker rm -fv`. The service token has no user, so it can't call /api/images/generate.

**ssh gotchas:** `docker compose exec -T` inside a `bash -s` script eats the rest of the script from stdin (add `</dev/null`); an ssh call that starts a background job or `compose run -d` can hang locally even after the VM is done, so write a script to /tmp on the VM, run it with nohup into a log, then cat the log in a separate call. The container has no curl; read a key with `docker compose exec -T axum_api printenv X </dev/null` into a shell var on the host, never print it.

**Never overwrite the VM Caddyfile:** it has blocks for other projects  that aren't in the repo.

**Live state (2026-12-12, API image ce7421135817):** `~/cloud/api/src/` and `docker-compose.yml` EQUAL origin/main 043d2ba. Rollback: tag `rollback-20261212` (= 3849b9754161) + `main.rs`, `admin_insights.rs`, `docker-compose.yml` `.bak-20261212`. NOT deployed and still different on the VM: auth/index.ts, auth entrypoint.sh, db/schema.sql, Caddyfile. LINEAR_API_KEY and NVIDIA_API_KEY are not in the server .env. Free plan runs on free models (ROUTER_FREE_MODELS defaults on). Full account: `docs/handoff/2026-12-13-deploy-and-checks.md`.

**Admin dashboard broke on 2026-12-12, fixed 2026-12-13:** a build from a clean checkout called `https://api.tryzwork.app` (CORS blocks it), because `VITE_ADMIN_API_BASE=` lived only in the untracked admin-web/.env. PR 447 makes empty the default. Live since 2026-12-13: main e167d27 (index-DwTgvV8-.js); previous one in `~/admin.tryzwork.app.bak-20261212`.
**How to apply:** after any admin deploy, make a request from the admin.tryzwork.app page itself (empty-body verify-password → 422, no password); a rendered sign-in page proves nothing.

The landing (tryzwork.app) deploys from `landing/` via Vercel git integration. `landing-legacy/` is archived reference and isn't deployed. zwork.ai is NOT ours (GoDaddy parked), so never reference it. See [[router-run-tagging-quota]].

**Web deploys (2026-11-21):**
- app.tryzwork.app: build `app/` with `npx vite build` in a clean worktree of the commit, then rsync dist to `/var/www/app.tryzwork.app`. Deployed 099daeb as index-D99qBE36.js; backup at `~/app.tryzwork.app.bak-20261121` (previous bundle index-B6QSfiYx.js).
- tryzwork.app is built from `site/` (Vercel project zworklander, see site/.vercel/project.json), not `landing/` as docs/INVENTORY.md says. It is NOT deployed on push to main: no Vercel status on commits, and the live build stayed at Nov 18 after main moved. Deploy by hand with `vercel --prod` from site/. The auto-mode classifier blocked Claude from running the vercel CLI, so the user runs it.
