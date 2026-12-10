---
name: ci-runs-on-main-only
description: ci.yml runs only on push to main / PRs into main and never builds Windows; release = PR → fast-forward main → tag; gate Unix-only code with cfg(unix)
metadata:
  type: project
---

`.github/workflows/ci.yml` triggers only on push to main and on PRs into main. Work on site/redesign went 150+ commits with no CI. The first release PR (Ryz3nPlayZ/zWork#183, v0.6.0) surfaced dead doc links, a flaky timestamp test and CodeQL alerts. All were fixed before merging.

**Why:** problems pile up silently on feature branches.

**How to apply:** for a release, open the PR early and let CI and CodeQL run. Merge by fast-forwarding main to the tested commit (`git push origin <sha>:refs/heads/main`), then tag that sha (see [[release-version-sync-check]]). CodeQL "Analyze (rust)" is slow and not required. The Homebrew tap's Casks/zwork.rb is NOT updated by release.yml; bump it by hand after the DMG is published.

CI never compiles for Windows: the Tauri check runs on Ubuntu only. The first v0.6.0 release run failed on Windows because the sidecar's bash tool used Unix-only `nix` and `process_group` without `#[cfg(unix)]` (fixed in 7c5feca). Gate any new process/signal/permissions code with `#[cfg(unix)]` (see mcp/transport.rs). A local `cargo check --target x86_64-pc-windows-msvc` fails on the C deps (ring, sqlite, zstd) because there's no MSVC toolchain.
