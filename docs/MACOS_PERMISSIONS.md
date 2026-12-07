# macOS permissions

How zWork gets its macOS permissions, why users were asked again and again,
what was fixed in code, and what still needs the owner's Apple Developer
account.

## Who needs which permission

Two apps appear in System Settings → Privacy & Security. That is deliberate:
CuaDriver is a separate, Developer ID signed app made by Cua, and its
signature can't be moved into zWork's.

| Permission | Asked for by | Used for |
|---|---|---|
| Accessibility | **CuaDriver** (`com.trycua.driver`) | Clicking and typing in other apps |
| Screen Recording | **CuaDriver** | Seeing other apps during desktop tasks |
| Screen Recording | **zWork** (`com.zwork.desktop`) | Share Window, which captures inside zWork itself |
| Microphone, Speech Recognition | **zWork** | Dictation. Both the zWork process and its WebKit helper count as zWork |
| Accessibility (optional) | **zWork** | Only the global hotkey |

The user therefore turns on **CuaDriver** for desktop control, and **zWork**
for dictation and Share Window. The permission card now says this plainly.

## Why it kept asking: root causes and evidence

All evidence comes from this machine on 2026-12-02 to 12-06. Sources were
`codesign -d -r-` and the TCC unified log
(`log show --predicate 'subsystem == "com.apple.TCC"'`). The TCC database
itself was not read: that needs Full Disk Access.

### 1. Re-asking after every update (all permissions, and the mic each time)

zWork ships **ad-hoc and linker-signed**:

```
$ codesign -dv -r- /Applications/zWork.app
Identifier=zwork-46e5d35bfa88e650
Signature=adhoc   flags=0x20002(adhoc,linker-signed)
Info.plist=not bound   Sealed Resources=none
designated => cdhash H"1e75aead3166457e17410b97db5312644dbe4bc1"
```

macOS stores each permission together with the app's *designated
requirement*. For an ad-hoc app that requirement is the exact hash of the
binary. Every new version or rebuild has a different hash, so macOS throws
the old answer away and asks again. tccd logs exactly that:

```
Failed to match existing code requirement for subject com.zwork.desktop
  and service kTCCServiceMicrophone          (5 times in 4 days)
  … kTCCServiceSpeechRecognition (2), kTCCServiceAccessibility (2),
  Downloads (4), Desktop (3), Media Library (3), Documents (2), All Files (2) …
```

Each mismatch is followed by `AUTHREQ_PROMPTING` for the zwork process.

On the owner's Mac it is worse: `/Applications/zWork.app` and the dev build
in `app/src-tauri/target/release/bundle/macos/zWork.app` share the bundle ID
but have different hashes. Running one after the other flips the stored
requirement each time, so the mic is asked for "every time".

`gh secret list` shows no `APPLE_*` secrets, so **every published release so
far was ad-hoc**, and every user hits this on every update.

**Fix: Developer ID signing (owner action, steps below).** With a team
signature the requirement becomes `identifier "com.zwork.desktop" and anchor
apple generic and certificate leaf[subject.OU] = TEAMID`, which stays the
same across updates.

### 2. "Granting zWork actually grants a helper"

There are two separate problems.

- **The backend used the wrong driver file.** zWork's first-run installer
  copies CuaDriver.app to `~/Applications`, but the backend
  (`find_cua_binary`) only looked in `/Applications`. On a clean Mac it then
  fell back to the bare `Contents/Resources/binaries/cua-driver` inside
  zWork.app. That file has signing identifier `cua-driver`, a different
  identity from `com.trycua.driver`. Permissions given to "CuaDriver" in
  System Settings never applied to it, and anything macOS recorded for it was
  an orphan entry the user could not match to anything in onboarding.
  **Fixed in code:** the backend now finds `~/Applications/CuaDriver.app` and
  never uses the bare file on macOS.
- **zWork's own identity is unreadable.** Ad-hoc signing gives zWork the
  identifier `zwork-46e5d35bfa88e650` with no bound Info.plist, so prompts and
  some Settings rows can show a hash-like name instead of "zWork".
  Developer ID signing fixes this (see 1).

### 3. Screen Recording works "about half the time"

- **Two apps need it, and each needs its own grant.** zWork's Share Window
  uses zWork's grant. Desktop tasks use CuaDriver's grant. Granting only one
  of them makes half the features work.
- **zWork's grant is pinned to the binary hash** (see 1), so it silently
  stops applying after an update or after running the other copy.
- **The status check could start the driver.** The Settings status check
  (`check_permissions(false)`) did a "warm-up" live read on its first run,
  and again after every idle shutdown of the driver. That read starts the
  CuaDriver daemon, and a daemon started that way keeps requesting Screen
  Recording (this is the earlier prompt loop). The log also shows the daemon
  asking for the **microphone** and macOS refusing it because CuaDriver lacks
  the `audio-input` entitlement:
  `kTCCServiceMicrophone requires entitlement com.apple.security.device.audio-input but it is missing`.
  **Fixed in code:** every live read from the status check is now gated on
  the daemon already running (`pgrep -f "CuaDriver.app/Contents/MacOS/cua-driver serve"`),
  so the check can never start it.

### 4. The mic asks every time

- **Main cause: the hash-pinned signature** (see 1). The log shows mic and
  speech prompts coming from the zwork process itself (msgID `87244.27–29`)
  and from its WebKit GPU helper, both attributed to `com.zwork.desktop`.
- **Not the cause: the WebView.** wry 0.55.1 answers WebKit's
  `requestMediaCapturePermissionForOrigin` with `Grant`, so `getUserMedia`
  shows no WebKit-level prompt (`wry_web_view_ui_delegate.rs:126`).
- **Not proven: a WebKit speech-recognition alert.** Dictation uses
  `webkitSpeechRecognition`. Whether WebKit shows its own per-launch alert
  for it when the UI delegate doesn't answer was not verified (it is not in
  `UIDelegate.mm`). If prompts continue on a Developer ID build, check this
  next.
- **Release builds would be refused the mic.** The old `entitlements.plist`
  had `audio-input` but was only applied when signing secrets existed. It
  also listed keys that don't exist. **Fixed:** the entitlements are now
  always named in `tauri.conf.json` and contain only real hardened-runtime
  keys.

## What changed in code

| File | Change |
|---|---|
| `sidecar-rust/src/cua/mcp_client.rs` | Driver lookup checks `/Applications` then `~/Applications`, and never uses the bare bundled `cua-driver` on macOS |
| `sidecar-rust/src/cua/mod.rs` | Status check never starts the daemon (`daemon_running()` gate). An installed but idle driver reports `driver_ok: true` |
| `app/src-tauri/src/main.rs` | Quitting zWork also stops the `~/Applications` copy of the driver |
| `app/src-tauri/entitlements.plist` | Only JIT, library validation and `audio-input`. Fake and sandbox-only keys removed |
| `app/src-tauri/tauri.conf.json` | `bundle.macOS.entitlements` is always set |
| `.github/workflows/release.yml` | Passes `APPLE_CERTIFICATE` and `APPLE_CERTIFICATE_PASSWORD`. Removes the injection step that wrote the literal string `${APPLE_SIGNING_IDENTITY}` |
| `app/src/components/PermissionPrompt.tsx` | Plain-language copy explaining that CuaDriver is zWork's helper app and that its switch is the one to turn on |

## Owner steps: Developer ID signing and notarisation

These need the owner's Apple Developer account. Nothing here was guessed or
set up automatically.

1. **Enrol** in the Apple Developer Program (organisation or individual,
   US$99/year). Note the 10-character **Team ID**.
2. **Create the certificate.** In Xcode → Settings → Accounts → Manage
   Certificates, click **+** and choose **Developer ID Application**. (Or
   create it at developer.apple.com → Certificates with a CSR from Keychain
   Access.)
3. **Export it.** In Keychain Access → My Certificates, right-click
   "Developer ID Application: NAME (TEAMID)" → Export → `.p12`, with a
   password.
4. **Create an app-specific password** at account.apple.com → Sign-In and
   Security → App-Specific Passwords. Notarisation uses it.
5. **Add GitHub repository secrets** (Settings → Secrets and variables →
   Actions):
   - `APPLE_SIGNING_IDENTITY`: `Developer ID Application: NAME (TEAMID)`
     (exact text from `security find-identity -v -p codesigning`)
   - `APPLE_CERTIFICATE`: `base64 -i cert.p12 | pbcopy`
   - `APPLE_CERTIFICATE_PASSWORD`: the `.p12` password
   - `APPLE_ID`: the Apple ID email
   - `APPLE_PASSWORD`: the app-specific password
   - `APPLE_TEAM_ID`: the Team ID
6. **Tag a release.** The workflow then signs with the hardened runtime and
   entitlements, notarises, and staples. Verify the result:
   ```
   codesign -dv --verbose=4 /Applications/zWork.app   # Authority=Developer ID Application…, flags=runtime
   codesign -d -r- /Applications/zWork.app             # designated => identifier "com.zwork.desktop" and anchor apple generic …
   spctl -a -vv /Applications/zWork.app                # accepted, source=Notarized Developer ID
   ```
7. **Expect one last round of prompts.** The first signed release asks users
   for each permission once more, because the identity changed from a hash
   to the team. After that, updates keep the grants.

**Local builds on the owner's Mac.** Export the same identity before
building, so the dev build and the installed app share one requirement:

```bash
APPLE_SIGNING_IDENTITY="Developer ID Application: NAME (TEAMID)" ./scripts/build-macos-release.sh
```

Without a Developer ID, a self-signed "Code Signing" certificate made in
Keychain Access (Certificate Assistant → Create a Certificate) also gives a
stable requirement on this one Mac. It is not valid for distribution.

## Clean-machine test plan

Use a fresh macOS user account or a VM (UTM). Do **not** run `tccutil reset`
on a machine you care about. Test a **Developer ID signed** build; on an
ad-hoc build, steps 6–8 are expected to fail.

1. **Install.** Open the DMG and drag zWork to Applications. Launch it.
   - Expect: Gatekeeper opens it without "unidentified developer" (signed
     build only).
   - Expect: `~/Applications/CuaDriver.app` exists after the first launch.
2. **No surprise prompts at launch.** Wait 60 s on the home screen and open
   Settings → Computer access, staying there 60 s.
   - Expect: **no** macOS permission dialog.
   - Expect: `pgrep -lf "cua-driver serve"` prints nothing (the status check
     did not start the driver).
   - Expect: the permission rows show Enable buttons, not install steps.
3. **Grant desktop control.** Click Enable for Accessibility.
   - Expect: the System Settings pane lists **CuaDriver**. Turn it on.
   - Expect: Screen Recording also lists **CuaDriver**. Turn it on.
   - Expect: there is no `cua-driver` or hash-named row in either list.
4. **Run a desktop task** ("open TextEdit and type hello").
   - Expect: it works with no further prompts.
5. **Idle and quit.** Wait for the idle shutdown (`pgrep` empty again), then
   reopen Settings → Computer access.
   - Expect: no dialog, and the driver is not restarted.
   - Quit zWork. Expect: `pgrep -lf "cua-driver serve"` prints nothing.
6. **Dictation.** Click the mic.
   - Expect: one Microphone and one Speech Recognition prompt, both naming
     **zWork**. Allow them.
   - Quit, relaunch, dictate again. Expect: **no prompt**.
7. **Share Window.** Use Share Window. Expect: one Screen Recording request
   for **zWork**. After allowing it and relaunching, capture works with no
   prompt.
8. **Update keeps grants.** Install the next signed version over the top
   (or rebuild with the same identity). Repeat steps 4, 6 and 7.
   - Expect: **no prompts.**
   - Check with
     `log show --last 10m --predicate 'subsystem == "com.apple.TCC"' | grep "Failed to match existing code requirement"`:
     expect no lines for `com.zwork.desktop`.
9. **Wrong-switch recovery.** In System Settings, turn CuaDriver's
   Accessibility off and zWork's on. Run a desktop task.
   - Expect: the in-chat card says to switch on CuaDriver, and its button
     opens the Accessibility pane.

## Not done, and risks

- **Developer ID signing needs the owner's account** (steps above). Until
  then, releases stay ad-hoc and causes 1 and 4 remain.
- **One more round of prompts.** The first signed release re-asks once for
  every permission (identity change), including folder access.
- **WebKit speech alert is unverified.** If dictation still prompts on a
  signed build, look at WebKit's speech-recognition permission path next.
- **CuaDriver version skew.** The installer never replaces an existing
  CuaDriver.app. On this Mac `/Applications` has the Swift driver 0.22.1,
  while releases bundle cua-driver-rs 0.5.7. Updating the bundled driver
  does not reach existing users.
- **The bare `cua-driver` file still ships inside the macOS bundle**
  (`tauri.conf.json` resources are shared by all platforms). It is unused on
  macOS now. Removing it needs a macOS-only resources override.
- **`daemon_running()` matches on the process command line**
  `CuaDriver.app/Contents/MacOS/cua-driver serve`. If a future driver renames
  `serve`, the status check stops reading live state (it shows "not
  running"), but it still never starts the daemon.
- **No status before the first use.** After a fresh launch, Settings can
  show permissions as not yet checked until the user clicks Grant or runs a
  desktop task. That is the price of never starting the driver from a poll.
- **The workflow's notarise step** runs after the DMG is built, so the
  stapled ticket is on the `.app` but not inside the DMG. Tauri itself also
  notarises during the build when `APPLE_ID`, `APPLE_PASSWORD` and
  `APPLE_TEAM_ID` are set. Check the first signed run, and drop the extra
  step if Tauri's own notarisation suffices.
