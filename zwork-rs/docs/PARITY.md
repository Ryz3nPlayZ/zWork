# Port parity matrix

Upstream reference: `zWork` @ `88f265bc` — Tauri v2 shell, React 18 frontend (~50k lines in
`app/src`), Rust sidecar `rwork-backend`, plus cloud API / admin / site projects.

The port keeps the **entire Rust sidecar** (it was already Rust) and rewrites the desktop shell
and UI in GPUI. Cloud API (`cloud-src`), admin dashboard (`admin-web`), marketing sites
(`site`, `landing`, `landing-legacy`, `gallery`, `video`) and the Chrome extension side panel
are server/web deliverables and are **not** part of the desktop GPUI binary.

Legend: ✅ ported · 🟡 partial / simplified · ⬜ deferred (planned P2) · n/a not desktop UI

## Shell & platform

| Feature | Status | Notes |
|---|---|---|
| Main window 1180×760, min 860×560 | ✅ | `main.rs` |
| Custom titlebar, drag region, min/max/close | ✅ | Drawn in GPUI; `start_window_move`, `minimize_window`, `zoom_window`, `quit` |
| Sidecar supervisor (token, spawn, logs, respawn 1/5/30s, kill process tree, save live replies) | ✅ | `backend.rs`; same env/contract as Tauri host |
| Health polling + offline banner + retry | ✅ | Raw TCP probe on `127.0.0.1:8787` |
| Single instance / deep links (`zwork://`) / tray menu / global hotkeys / autostart | ⬜ | GPUI 0.3 has no built-in tray/hotkey/single-instance; tracked in guide |
| Custom app/dock icons, macOS vibrancy, translucent wallpaper, zoom levels | ⬜ | Parchment tokens only |
| In-app updater (Tauri updater + GitHub fallback) | ⬜ | No GPUI equivalent wired |
| Telemetry/PostHog client | 🟡 | Privacy toggles exist in Settings; events are not sent by the UI |

## Auth & onboarding

| Feature | Status | Notes |
|---|---|---|
| Email/password sign-in & sign-up | ✅ | `POST /api/desktop/auth/email/*`, error messages parsed |
| Google OAuth via system browser + loopback | ✅ | `cloud_auth.rs` (nonce-verified callback page, code exchange) |
| Stored session restore (`/api/session`) + logout | ✅ | `prefs.json` token; invalid tokens return to Login |
| Local mode (no cloud account) | ➕ | Added for usability; original gates on cloud sign-in |
| Onboarding (pick first job + look, skip) | 🟡 | Welcome card, theme picker, Get started / Skip → `/api/onboard/*` |
| Cloud token synced into sidecar as `zwork_router` key / managed models upsert | ✅ | After sign-in and session restore (`spawn_cloud_sync`): key, hosted models, and `default_model` = `zwork-auto` when none is set. A failure shows a banner with Try again. Not synced: team-only models (`syncTeamModels`) and the legacy-router migration |
| Access-code / team coupon redeem, desktop billing return | ⬜ | |

## Core chat (P0)

| Feature | Status | Notes |
|---|---|---|
| Sidebar: New chat, Home, Inbox, Notes, Scheduled, Projects, Settings, chats list, account row, sign out | ✅ | Sidebar width 248px, collapse via Ctrl+B or button |
| Chat landing (greeting, composer, suggestion chips, no-model hint) | ✅ | Suggestion chips send a starter prompt |
| Chat history load (`GET /api/chats/:id`), temp chat → server id reconciliation | ✅ | Aliases map keeps the active stream attached |
| Streaming send (`POST /api/chat/stream` SSE) | ✅ | Full SSE frame parser; `chat`, `delta`, `thinking_*`, `meta`, `status`, `backup_model`, `spend_*`, all tool events, `permission`, `permission_recovery`, `ask_question`, `card`, `todo_update`, `usage`, `compaction`, `queue`, `queued`, `user_message`, `message_ids`, `needs_setup`, `error`, `done`/`end`, `heartbeat`, `run_state` |
| Stop generation (`POST /api/chats/:id/stop`) + abort task | ✅ | Composer button switches to Stop |
| Re-attach dropped stream via `/run/live?after=` | ✅ | A drop re-attaches from the last event seen (no duplicates), up to 5 tries with 1–5 s waits, then shows the error. Retry picks up a run that is still going and only re-sends if it ended. Not yet seen in the window |
| Retry after error | 🟡 | Retry re-sends last user message |
| Regenerate a reply | ✅ | Latest reply only. `POST /api/chats/:id/messages/:mid/truncate`, then re-sends the question |
| Message rendering: roles, bubbles, copy | ✅ | |
| Markdown: headings, paragraphs, bold/italic/strike/inline code/links, lists, quotes, rules, GFM tables, fenced code w/ copy | ✅ | `pulldown-cmark` + `StyledText` highlights |
| Artifacts: `[[DOCUMENT]]` blocks and substantial fenced pages/charts/diagrams/sheets/code become cards with a Claude-style side panel (Preview/Table/Chart/Diagram/Source, rendered HTML/SVG preview, syntax-highlighted source, copy, download, open in browser) | yes | `artifacts.rs` (parser + tests), `ui/artifact.rs`; HTML/SVG previews render through headless Edge/Chrome. Native `create_artifact` tool call (real function calling + tool prompt) is enabled for OpenCode and Claude-family models; other models keep the prompt-block fallback. |
| Syntax highlighting in code blocks | ✅ | Same highlighter as the artifact panel (`artifact::highlight_line`); blocks with no language or over 20 KB stay plain |
| KaTeX math / ```ui blocks | no | Rendered as code; ```chart / ```mermaid / ```html blocks open as artifacts |
| Thinking section (collapsible) | ✅ | |
| Tool cards (status, risk, expandable input/result, action card) | ✅ | `tool_use`, `tool_start`, `tool_progress`, `tool_result`, `tool_complete`, `activity` |
| Files the agent made: chips under a finished reply for `file.ext` code spans and local links that exist (`/api/files/stat`), click opens in the default app, folder button shows it (`/api/files/open`); `generate_image` results and made pictures (png/jpg/gif/webp/bmp) show inline via `/api/files/output-image`, plain, no WebGL effect | 🟡 | `files.rs`; parsing tested. Not yet: in-app preview of text/web pages (`/api/files/page`), svg inline, pictures from `![](path)` in a reply (still a placeholder chip) |
| Export a reply to Word / PDF (`/api/export/docx`, `/api/export/pdf`) | ⬜ | The React app has the calls in `api.ts` but no button or menu uses them, so there is nothing to match yet |
| Permission gate card (Allow / Deny) | ✅ | `/gate/:gate_id/approve|reject` |
| Ask-question card (options + free-text via composer) | ✅ | `/answer-question` |
| Todo panel above composer | ✅ | |
| Attachments: file picker, paste, drag-drop (`/api/uploads`) | 🟡 | + opens the native picker, drop onto the composer works, pasting a copied picture or copied files attaches them (text that comes with a picture still pastes as text; on Linux the clipboard gives only a picture or text, and copied files paste as their names), chips are removable, files go in the send body. Not done: editing a sent message's files, files while a reply streams |
| Edit a sent message | 🟡 | Pencil on hover, inline editor, Save re-sends (`POST .../rewind` with `user_index` + `text`, like the React app). Not done: changing the files on it |
| Fork from a reply | ✅ | `POST /api/chats/:id/fork` |
| Rewind to here / branch history (`/branches`) | ⬜ | The React app has no separate Rewind button: edit is the rewind. Restoring parked branches isn't built |
| Group chats / Crew members / shared rooms | ⬜ | Sidecar routes exist; UI deferred |
| Slash templates, dictation mic, Share Window, queue chips (`steer`/`follow-up`/`next-run`) | 🟡 | Sending mid-reply steers into the run (`POST .../steer`); each waiting message shows as a chip with an x (`.../queue/:id/cancel`). Not done: the separate Queue-as-follow-up / next-run buttons, Stop handing queued text back to the composer, Share Window |
| Model picker (model list, default model persist) | 🟡 | Picker lists models, sets default via `/api/settings`; effort chosen in Settings → General |
| Security preset chip (Ask first / Auto-edit / Plan only / Full access) | ✅ | Cycles `plan_mode` + `auto_approve_destructive` |
| Web search toggle | ✅ | Sends `web_search_enabled` |
| Keyboard shortcuts: Ctrl+N, Ctrl+B, Ctrl+L, Ctrl+, (comma), Ctrl+Q | ✅ | Bound in `main.rs` |
| Ctrl+K search modal | 🟡 | Ctrl+K (Cmd+K on macOS) and the sidebar search button open it. Searches chat titles and previews, plus New chat, Settings, Today, Inbox, Notes, Scheduled, Projects. Arrows, Enter, Esc. Not done: React's extra entries (Models, Memory, Usage, Connectors, Skills, Plan), result grouping by date |

## Pages

| Page | Status | Notes |
|---|---|---|
| Settings → General (effort, default toggles, current model) | ✅ | |
| Settings → Appearance (System/Light/Dark + Parchment swatches) | ✅ | 13 upstream schemes + wallpapers not ported |
| Settings → Models (available models, provider keys, custom models add/remove) | ✅ | `/api/providers`, `/api/settings`, `/api/custom-models` |
| Settings → Usage (month spend/plan/limit, by-model bars) | ✅ | `/api/usage/month` |
| Settings → Privacy (telemetry, error reports, privacy mask, learn, memory) | ✅ | Persisted through `/api/settings` |
| Settings → Help & about (version, engine, links) | ✅ | |
| Settings → Notifications/Voice/Connected apps | ⬜ | |
| Settings → Account (who is signed in, plan badge, sign out / sign in) | ✅ | Sign in now starts Google sign-in (the button used to call sign out) |
| Settings → Usage & plan (plan card, Upgrade / Manage plan) | 🟡 | Upgrade opens `app.tryzwork.app/plan` in the browser; React shows its in-app Plan page |
| Settings → Computer access (macOS desktop-control steps, Chrome extension pairing, skip-risky-check switch) | ✅ | `/api/desktop/status`, `/permissions/grant`, `/api/browser-bridge/status`, `/api/extension/*`. Windows/Linux show browser + safety only, as React does. "Asked" memory lasts until the app closes (React keeps it on disk) |
| Provider catalog browser + Ollama pull + runtime installer | ⬜ | Catalog fetched, not rendered |
| Today (greeting, stat tiles, meetings/overnight/waiting, empty state) | 🟡 | `/api/today`. Widgets written as OpenUI Lang specs are drawn on Home natively (`genui.rs`, `ui/views/genui_view.rs`: all 15 library parts, tables and charts full width); page widgets open in the browser. No Bento drag/resize or embedded widget pages |
| Inbox (list, unread badge, mark read/all read, done, delete, approve) | ✅ | `/api/inbox*` |
| Notes (list/search, create, load, edit title+Markdown body, save, delete) | ✅ | `/api/notes*` (`body` field) |
| Scheduled (list, enable toggle, run now, delete, create + edit form) | ✅ | New/Edit dialog: name, what to do, every day / weekdays / some days / every few hours, time or interval, only-when-changed, pause. Not done: crew member, email-trigger creation, week view; time is typed as 24-hour HH:MM |
| Projects (list cards, create, rename, edit purpose + instructions, delete) | 🟡 | Pencil on a card opens Edit (name, purpose, instructions, delete; chats move to the main list, folder untouched). Not done: files, memory, timeline, folder change, star, icon |
| Crew page | ⬜ | |
| Meetings & dictation | ⬜ | Sidecar endpoints exist; Whisper optional feature |
| Finance workbench | ⬜ | |
| Connectors (Composio, MCP) & Skills store | ⬜ | |
| Analytics / Plan / Billing | ⬜ | |
| Admin / Mail / Pilot / Companion overlay | n/a | Web-only, hidden, or disabled upstream |

## Backend (`zwork-backend`)

| Item | Status | Notes |
|---|---|---|
| Full upstream sidecar-rust copy (Axum, agent loop, tools, stores, finance, meetings, etc.) | ✅ | `crates/zwork-backend` |
| Whisper/whisper.cpp | 🟡 | Optional Cargo feature `whisper` (needs libclang); disabled by default |

## Known differences / risks

- The GPUI UI is new code; only the **backend contract** is shared and verified against payloads
  from a live sidecar. Edge cases from the 50k-line React app (group threads, file attachments,
  re-attach recovery, branches, deep links) are not at parity yet.
- The port adds a “local mode” and starts the welcome screen with a simpler theme picker.
- Notes editor uses a plain Markdown textarea (no side-by-side preview).
- Build requires MSVC + Windows SDK; release builds also need `fxc.exe`.
