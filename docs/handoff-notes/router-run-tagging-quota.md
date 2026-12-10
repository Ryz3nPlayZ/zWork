---
name: router-run-tagging-quota
description: Hosted-router quota counts runs, not calls, only if the sidecar sends x-zwork-run-id; pi port dropped it (fixed 34798b5 + API 2ae2e22, API deployed 2026-10-09, desktop v0.6.0 tagged 2026-10-17); admin Jobs tab tracks untagged share
metadata:
  type: project
---

The cloud router bills one quota message per **root** request. From the pi port until 2026-10-09 the sidecar sent router calls with only auth, so every step of a task was a root: a ten-step task cost ten messages, and app_version/os were blank (old builds send os="desktop").

Fixed in two places: the sidecar (34798b5) sends x-zwork-run-id, x-zwork-trigger (schedule|chat|background), x-zwork-app-version, x-zwork-os and chat/project ids; scheduler run ids start with `sched_`. The API (2ae2e22, `infer_request_kind` in cloud-src/api/src/main.rs) treats a call with a run id and no x-zwork-request-kind as a continuation when the user already has a request under that run. It stores `gateway_requests.run_trigger`.

**Why:** the positioning wedge is recurring scheduled paperwork ([[zwork-positioning-wedge]]), so scheduled-run usage is the key metric. It is measured by /api/admin/metrics/jobs and the admin Jobs tab.

**How to apply:** the API side was deployed to prod on 2026-10-09 (migration added run_trigger). The sidecar side shipped in desktop v0.6.0 (tagged 2026-10-17); traffic from older builds stays untagged. Untagged traffic falls as users update; the Overview flags it above 5%. Background/title calls still get their own run id and count as roots. Whether they should is an open policy question for the user. Any new router call path must forward the run id. See [[release-version-sync-check]], [[pi-harness-port-status]].
