# Desktop control on macOS

How zWork gets permission to see and use other apps on a Mac, and how to
clean up the permission rows that older builds left behind.

## What people see

Desktop control runs in a small helper app shipped inside zWork:
**zWork Desktop Control**. It has zWork's icon and one fixed identity,
`com.zwork.desktop.control`. In System Settings → Privacy & Security it is one
row under Accessibility and one under Screen Recording. No other name
(CuaDriver, cua-driver, a hash) should appear for desktop control.

Setup is two steps, both in the first-run card and in Settings → Computer
access:

1. **Control your apps** (Accessibility).
2. **See your screen** (Screen Recording). Enabled once step 1 is on.

The first click on a step asks macOS once. After that the button opens the
right System Settings page, and the hint says to switch on
*zWork Desktop Control*. zWork polls a read-only status route every 2 s while
the card is visible (and on window focus), so the step turns to **On** by
itself. There is no restart and no prompt loop.

## How it works

| Piece | Where | What |
|---|---|---|
| Helper build | `scripts/build-desktop-helper.sh`, `scripts/desktop-helper.lock` | Downloads the pinned driver release, checks its SHA-256, renames it, gives it zWork's icon and the fixed bundle id, signs it, and checks the ad-hoc cdhash against the lock |
| Bundling | `scripts/prepare-bundle.cjs`, `app/src-tauri/tauri.macos.conf.json` | Builds the helper when it is out of date and copies it to `zWork.app/Contents/Helpers/CuaDriver.app` |
| Lookup | `sidecar-rust/src/cua/helper.rs` | The backend only ever runs that helper on macOS. It never uses a bare `cua-driver` file or a CuaDriver.app installed elsewhere |
| Status | `GET /api/desktop/status` | Read-only: asks the helper with `--status-only`, never starts the daemon, never prompts. Cached 1.5 s |
| Grant | `POST /api/desktop/permissions/grant` | Asks for **one** missing permission per call, Accessibility first |
| Daemon | `$TMPDIR/zwork-desktop-control.sock` | zWork's own socket, so it never shares a daemon with a separately installed CuaDriver. Quitting zWork stops it |

Two details that matter:

- **The folder is still called `CuaDriver.app`.** The driver only shows the
  macOS prompts when it runs from a path containing
  `/CuaDriver.app/Contents/MacOS/`. People never see the folder name; the
  name in prompts and System Settings comes from the helper's Info.plist.
- **Screen Recording needs a helper restart.** macOS applies a new Screen
  Recording grant only to a fresh process. When the status route sees the
  grant appear, the backend restarts the helper once
  (`sidecar-rust/src/cua/mod.rs`, `HELPER_LACKS_SCREEN`).

### Signing and identity

- **Default (dev and unsigned releases): ad-hoc.** macOS pins the grant to
  the helper's exact hash, which the lock file fixes per driver version. A
  zWork update that keeps the same driver version keeps the grant. Bumping
  `version` in the lock asks people for both permissions again. The lock's
  `cdhash` is what the release runner (GitHub `macos-15`) signs. codesign on
  other macOS versions signs the same bytes to a different hash, so a local
  build only warns, while a mismatch in CI fails the build. If a runner image
  update changes it, copy the new hash from the failed log into the lock:
  that release will ask people for both permissions again.
- **Releases with Apple secrets: Developer ID.** `release.yml` passes
  `APPLE_SIGNING_IDENTITY` as `ZWORK_HELPER_SIGN_IDENTITY`, so the helper is
  signed with the same team as zWork. The grant then survives driver updates
  too, and notarisation accepts the nested helper. The cdhash check is skipped
  for a real identity.

### Overrides (tests and debugging)

| Variable | Effect |
|---|---|
| `ZWORK_DESKTOP_HELPER` | Path to a helper `.app` to use instead of the bundled one |
| `ZWORK_DESKTOP_SOCKET` | Socket path. E2E and manual tests set it so they never touch the owner's running zWork |
| `ZWORK_HELPER_SIGN_IDENTITY` | Codesign identity for the helper build (default `-`, ad-hoc) |
| `ZWORK_HELPER_TARBALL` | Build from a local release tarball instead of downloading |
| `ZWORK_HELPER_UPDATE_LOCK=1` | Write the new ad-hoc cdhash into the lock file (only meaningful on the release runner) |
| `ZWORK_STRICT_DRIVER=1` | Fail the bundle step if the helper is missing (set in the release workflow) |

The helper is always started with update checks and telemetry turned off.

## Cleaning up old permission rows

Older builds asked for desktop-control permissions under several identities:
CuaDriver (`com.trycua.driver`), the bare `cua-driver` file, and many ad-hoc
zWork builds that all show as "zWork". Those rows do nothing now, but they
confuse people.

**Nobody runs these automatically, and zWork never runs them.** A user (or
the owner, on their own Mac) runs them by hand, once, after installing a
build with zWork Desktop Control. Each command is scoped to one service and
one old identity, so nothing else on the Mac is touched.

```bash
# Old CuaDriver rows (the separate CuaDriver app zWork used to install)
tccutil reset Accessibility com.trycua.driver
tccutil reset ScreenCapture com.trycua.driver
```

```bash
# Old "zWork" Accessibility rows from ad-hoc builds. zWork itself only needs
# Accessibility for the optional global hotkey; it asks again if used.
tccutil reset Accessibility com.zwork.desktop
```

Do **not** reset `ScreenCapture`, `Microphone` or `SpeechRecognition` for
`com.zwork.desktop` unless those rows are also stale: Share Window and
dictation use zWork's own grants, and a reset makes macOS ask again.

Rows made by the bare `cua-driver` file have no bundle id, so `tccutil`
cannot target them. Remove them in System Settings → Privacy & Security →
Accessibility / Screen Recording: select the row and click **−**.

The old `~/Applications/CuaDriver.app` that earlier zWork versions installed
is no longer used. It can be dragged to the Bin.

## Checking a build

```bash
# Identity and signature of the shipped helper
codesign -dv --verbose=2 /Applications/zWork.app/Contents/Helpers/CuaDriver.app
defaults read /Applications/zWork.app/Contents/Helpers/CuaDriver.app/Contents/Info.plist CFBundleIdentifier
```

Expect `Identifier=com.zwork.desktop.control` and the display name
`zWork Desktop Control`. Then follow the clean-machine plan in
`docs/MACOS_PERMISSIONS.md`.
