# Native app: test builds and updates

The native app (`zwork-rs/`) can be downloaded as **zWork Test** and opened next
to the zWork you already use. It has no developer certificate and is never
released.

## Get a build

Every change to the native app that lands on the `gpui` branch makes a new build.
For a pull request, add the `test build` label. Open GitHub → Actions →
**Native app test builds**, pick the newest finished run and download one of
these (kept for 7 days):

| Computer | Download |
| --- | --- |
| Mac with Apple silicon (M1 or later), macOS 12+ | `zWork-Test-mac-apple-silicon` |
| Mac with an Intel chip, macOS 12+ | `zWork-Test-mac-intel` |
| Windows 10 or 11, 64-bit | `zWork-Test-windows-x64` |

The **Run workflow** button only appears once the workflow file is on the default
branch.

## Open it on a Mac

1. Double-click the download, then double-click `zWork-Test.zip` inside it, if
   your browser didn't already unpack them. You get **zWork Test**.
2. Drag **zWork Test** into **Applications**.
3. Double-click **zWork Test**. macOS says it can't check the app, because the
   build has no developer certificate. Click **Done**, not Move to Trash.
4. Open **System Settings → Privacy & Security**, scroll down to the line about
   zWork Test, click **Open Anyway** and confirm. (On macOS 14 or older you can
   instead right-click the app and choose **Open**.)

Do steps 3 and 4 again for each new build.

**If macOS says the app is damaged, or there is no Open Anyway button:** open
**Terminal** (press Cmd+Space, type Terminal, press Return), paste this line,
press Return, then open the app again:

```bash
xattr -dr com.apple.quarantine "/Applications/zWork Test.app"
```

CI checks that the app's seal is intact after unpacking and that the app opens.
It can't show the messages in steps 3 and 4: they describe what macOS normally
does with such an app, and nobody has clicked through them on a real Mac yet.

macOS asks for the microphone and folders again, because this is a separate app
to it, and may ask again after each new build.

## Open it on Windows

1. Right-click the download and choose **Extract All**. Don't open the app from
   inside the zip: it needs the files next to it.
2. Move the **zWork Test** folder where you like (Program Files is fine).
3. Open the folder and double-click **zWork Test**.
4. If a blue "Windows protected your PC" window appears, click **More info**,
   then **Run anyway**.

To remove it, close it and delete the app or folder, then its data folder below.

## Next to the shipped zWork

| | Shipped zWork | zWork Test |
| --- | --- | --- |
| Identifier | `com.zwork.desktop` | `com.zwork.desktop.test` |
| Backend port | 8787 | 8797 |
| Backend program | `zwork-backend` | `rwork-backend` |
| Data, Mac | `~/Library/Application Support/zWork` | `~/Library/Application Support/zWork Test` |
| Data, Windows | `%LOCALAPPDATA%\zWork` | `%LOCALAPPDATA%\zWork Test` |

The name, port and folder are set at the top of
`zwork-rs/crates/zwork-app/src/backend.rs`. Even if `ZWORK_PORT`, `ZWORK_HOME`
or `ZWORK_APP_HOME` points at the shipped app, the native app uses its own.

Why this matters: with the shared port and folder it used before,

- **Windows:** opening the native app stopped the shipped app's backend and took
  its port. The shipped window then got "not allowed" answers (each app has its
  own token), restarted its backend a few times without getting the port, and
  gave up until the native app closed.
- **Mac:** the native app couldn't get the port, was refused by the shipped
  backend, and gave up.
- **Both:** a backend starts its scheduled tasks and picks up interrupted
  replies *before* it finds out the port is taken. So two programs could work on
  the same chats for a moment.

### What doesn't work in test builds

- **Your existing chats, settings and sign-in aren't there.** It starts empty.
- **The Chrome extension.** It only knows port 8787, so it keeps working with
  the shipped zWork and never talks to a test build. It isn't included.
- **Desktop control.** The helper isn't included: a second copy would share its
  macOS permissions, and on Windows its background program, with the shipped app.
- **`zwork://` links** (such as the one in the email you get when you create an
  account) open the shipped zWork.
- New projects still get a folder in the same place as before (`~/zWork` on a
  Mac, `Documents\zWork` on Windows), with an unused name.
- Open one copy at a time. On Windows, opening a second one restarts the first
  one's backend.

## Updates (not built)

**Today (Tauri).** The app reads `latest.json` from the newest GitHub release,
checks the download against a public key built into the app, then replaces
`zWork.app` on a Mac or runs the installer silently on Windows. zWork's own
Windows installer hooks stop the old backend first, so its file isn't locked.

**Recommendation: keep the feed, the key and the file formats, and replace only
the code in the app that reads them.**

- The same `latest.json`, the same signing key and the same `release.yml`
  outputs (`.app.tar.gz` and NSIS `.exe`, each with a `.sig`).
- Then the switch is an ordinary update: the shipped Tauri app downloads the
  first native release and replaces itself. Nobody reinstalls. A new feed or key
  would strand everyone on the old app.
- For that release the native app takes over the shipped name, identifier, port
  and data folder, and is signed with the same Developer ID, or macOS asks for
  every permission again. Windows needs a real installer that replaces the old
  files in the same folder, with the same stop-the-backend step.
- In the app: check at launch and daily, download in the background, verify the
  signature **before** touching anything, then offer "Restart to update". Save
  replies and stop the backend first. Keep the old `.app` until the new one has
  opened once.
- Look at an existing updater library that reads Tauri's format before writing
  one (`cargo-packager-updater` is the first to try; not evaluated yet).
- Avoid Sparkle/WinSparkle and the app stores for now: each brings its own feed
  and keys, and two paths to maintain.

Before the first native release: test Tauri → native → native on a real Mac and
PC with the owner's data copied, and test going back. Rolling back needs chats
the old app can still read.

Test builds must never update themselves from this feed: they would turn into
the shipped app.
