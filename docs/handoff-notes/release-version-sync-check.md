---
name: release-version-sync-check
description: "Before tagging a zWork release, verify the version files agree (scripts/check-version-sync.py); CI guard fails the build if one lags"
metadata:
  type: project
---

zWork's release CI (`release.yml` → `Verify version sync` → `scripts/check-version-sync.py`) hard-fails if these don't match, and also if the tag version differs from them:

- `app/package.json` (`"version"`)
- `app/src-tauri/tauri.conf.json` (`"version"`)
- `app/src-tauri/Cargo.toml` (`version = "..."`)
- `sidecar-rust/Cargo.toml` (checked since 34798b5: the sidecar reports its own version to the router as `x-zwork-app-version`)
- `Casks/zwork.rb` only if it exists. It was removed in v0.5.2 and the script was made conditional on 2026-09-29; before that fix the next release would have failed. pyproject.toml is gone too.

Also bump (not enforced): `app/package-lock.json`.

**How to apply:** bump all in one commit, run `python3 scripts/check-version-sync.py` (works locally now, no tomllib needed), then tag. 0.6.0 = the pi-harness launch release.

See [[cua-driver-dependency-model]], [[router-run-tagging-quota]].
