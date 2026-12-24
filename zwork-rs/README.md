# zWork — native Rust + GPUI port

A native rewrite of [zWork](https://github.com/Ryz3nPlayZ/zWork) (`git 88f265bc`, v0.8.7) using
[GPUI 0.3](https://gpui.rs/) instead of Tauri v2 + React.

```
zwork-rs/
  Cargo.toml                 workspace
  crates/
    zwork-app/               native desktop UI (GPUI Kit 1.0 / gpui-component 1.0)
      src/main.rs            window + keybindings
      src/app.rs             Root state, actions, sidecar/cloud event loop
      src/api.rs             HTTP + SSE clients (sidecar + cloud)
      src/backend.rs         sidecar supervisor (spawn, token, respawn, kill tree)
      src/cloud_auth.rs      browser Google OAuth capture + browser open
      src/model.rs           chat/message model + SSE StreamEvent reducer
      src/markdown.rs        pulldown-cmark -> blocks (+ inline styles)
      src/theme.rs           Parchment tokens (light/dark)
      src/prefs.rs           prefs.json (replaces localStorage)
      src/ui/                login/onboarding, sidebar, chat, markdown render,
                             settings, Today/Inbox/Notes/Scheduled/Projects
    zwork-backend/           local Axum agent engine (copy of upstream sidecar-rust)
  docs/
    SAFETY_AUDIT.md          static anti-malware review of the upstream clone
    INVENTORY.md             upstream desktop app + backend contract inventory
    GPUI_GUIDE.md            verified GPUI 0.3 / GPUI Kit API notes
    PARITY.md                what is ported vs deferred
```

## Run

Prereqs: Rust 1.100+ with MSVC + Windows SDK (for GPUI), Windows 10/11.

```powershell
cd zwork-rs
cargo build -p zwork-backend -p zwork-app
.\.cargo-target\debug\zwork.exe        # or: cargo run -p zwork-app
```

The app finds `rwork-backend.exe` next to itself (or `ZWORK_BACKEND_BIN`). Data lives in
`%LOCALAPPDATA%\zWork Test` (`prefs.json`, `backend.log`); the sidecar home is `…\zWork Test\state`
(override with `ZWORK_APP_HOME` / `ZWORK_HOME`). The sidecar listens on `127.0.0.1:8797` with a
per-run `x-zwork-token`, exactly like the Tauri host did.
The name, port and folder differ from the shipped app's on purpose, so both can run at once: see
[docs/NATIVE_PACKAGING.md](../docs/NATIVE_PACKAGING.md).

### Build notes

- `whisper-rs` (offline speech-to-text) is optional in `zwork-backend` because it needs
  `libclang`. Without it, dictation/meeting transcription returns a clear error.
  Enable with `cargo build -p zwork-backend --features whisper` on a machine with LLVM.
- GPUI renders with Direct3D 11 + DirectWrite on Windows. A release build uses `fxc.exe`
  from the Windows SDK; set `GPUI_FXC_PATH` if it isn't found.
- `--release` link/compile of GPUI is heavier; debug builds open fine.

## Signing in

- **Continue with Google**, the only way in in the shipped app (opens the system browser and
  captures the one-time code on a loopback listener, then exchanges it at `api.tryzwork.app`).
- **Continue without an account** (no cloud user; use your own model keys) shows only while the app
  is called "zWork Test".
- On first run the app shows a minimal Onboarding card (theme choice + Get started / Skip).

## Adding a model

Settings → Models: paste an OpenAI / Anthropic / zWork Router key, or use “Add a model” for any
OpenAI- or Anthropic-compatible endpoint (credential id + model id + optional base URL/key).
Then pick the model in the chat header or composer picker.

## Tools for added models

Turns on zWork's hosted router keep the default tool menu. When the chosen model was added by
the user (opencode / opencode-go, a custom OpenAI- or Anthropic-compatible endpoint, Claude Code,
ChatGPT plan or a CLI model), zWork unlocks the extended dev/coding toolset on top of the usual
`read`/`edit`/`write`/`grep`/`find`/`ls`/`web_fetch` tools:

| Tool | What it does |
| --- | --- |
| `bash` | Each command starts fresh in the working directory; 180 s default timeout; `run_in_background: true` starts dev servers, watchers and long builds |
| `bash_output` / `kill_shell` | Read new output from a background shell and check whether it is still running / stop its whole process tree |
| `apply_patch` | Apply a multi-file unified diff in one call, validated in memory before anything is written (preserves line endings and BOM; creates and deletes files) |
| `symbols` | Fast code outline: functions, classes, types and constants across Rust, TS/JS, Python, Go, Java/Kotlin/C#/Swift, C/C++, Ruby, PHP and shell |
| `git` | `status`, `diff`, `log`, `show`, `branch` (list / switch / create), `add`, `commit` (network and history-rewriting commands stay in `bash`) |

Plan mode keeps only the read-only subset (`read`, `grep`, `find`, `ls`, `symbols`, `web_fetch`,
`git` status/diff/log/show/branch listing, `bash_output`). Sub-agents on an added model get the
dev tools too, without background shells.

See [docs/PARITY.md](docs/PARITY.md) for the exact feature matrix.
