---
name: zwork-native-verify
description: QA for the native GPUI app in zwork-rs/ (gpui branch) - which checks to run, how to find unwired plumbing (app calls that hit no backend route, features the current app has that the port lacks), and how to report it. Load before saying a zwork-rs change is done, and when asked to hunt for plumbing work in the port.
---

# Verify the native app (zwork-rs)

`zwork-rs/` is the GPUI port of zWork: `crates/zwork-app` (the window),
`crates/zwork-backend` (the local backend, package `rwork-backend`),
`crates/zwork-voice`. Work happens on branches cut from `gpui`, merged back
by PR. CI: `.github/workflows/zwork-rs.yml`.

The React app's checks (`zwork-verify`, Playwright) don't apply here: a
browser can't drive a GPUI window. Use these instead.

## 1. Run the checks (from `zwork-rs/`)

Needs Rust 1.100 or newer (`rustup update stable`).

```bash
cargo build --workspace --all-targets
cargo test --workspace
python3 scripts/plumbing-check.py --list      # every app call reaches a route
cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::correctness
```

On Linux, GPUI and audio need: `pkg-config libssl-dev libxkbcommon-dev
libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev
libfontconfig-dev libasound2-dev libvulkan-dev libzstd-dev`.

Never run anything on port 8787: that's the owner's live app. The plumbing
check picks a spare port. To run the app against a test backend, set
`ZWORK_PORT=8799` and a throwaway `ZWORK_APP_HOME`.

## 2. Hunt plumbing

The port has a UI that looks done in places where nothing is wired behind it.
Three ways to find that:

1. **Dead wires.** `plumbing-check.py` starts a real backend and requests
   every `/api/...` path the app's code contains. A path that hits no route
   is reported DEAD with the file and line that calls it. Fix the caller or
   add the route; don't add a stub that returns 200.
2. **Missing features.** `plumbing-check.py --parity` lists backend paths the
   current React app (`app/src`) calls that the GPUI app never does, grouped
   by area (chats, skills, mail, meetings...). Each group is a feature or
   part of one the port hasn't wired. Cross-check `zwork-rs/docs/PARITY.md`
   and keep it current when you close a gap.
3. **Hollow UI.** Search the app for buttons and menu items whose handler is
   empty, logs, or only flips local state:
   `grep -rnE "todo!|unimplemented!|TODO|FIXME|not (yet )?implemented|coming soon" crates/zwork-app/src`
   plus `on_click` handlers that never reach `api::` or a backend call.
   For each, say what the user would expect to happen and what happens.

Report plumbing findings as a list: what the user sees, what's missing
behind it, the file and line, and the smallest fix. Group by area so the lead
can turn each group into one Linear issue (team THE).

## 3. Two backends

`crates/zwork-backend` is a copy of `sidecar-rust/` with extra features
(artifacts, motes, chat organizer). Until they're merged into one, a fix to
shared backend code goes in both places, or note in the PR that it didn't.
`diff -rq sidecar-rust/src zwork-rs/crates/zwork-backend/src` shows the drift.

## 4. Done means

- The checks above pass locally and in CI.
- A new or changed backend call has a test, or shows up in the plumbing check.
- You say which platform you built on. Windows is the port's main target;
  if you only built on Linux, say so: CI's Windows job is the check.
- You say plainly that you didn't see the window if you didn't run the app.
