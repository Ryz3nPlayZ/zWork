# zWork Desktop — Engineering Inventory for the GPUI Port

Source: `C:\Users\wired\Desktop\zwork-rust-prt\zWork` @ `88f265bc` ("Tray menu: record a meeting without opening the app first (#583)").
Stack: Tauri v2 shell (`app/src-tauri`, binary `zwork`) + React 18 / Vite / Tailwind 3 frontend (`app/src`) + local Rust sidecar `rwork-backend` (`sidecar-rust`, Axum, externalBin `binaries/zwork-backend`), which itself talks to the cloud router `https://api.tryzwork.app/api`.

Sizes (physical lines, `.ts/.tsx/.css/.js`, tests included):

| Area | Files | Lines |
| --- | --- | --- |
| `app/src` total | — | **50,036** |
| `app/src/components` | 142 | 35,832 |
| `app/src/lib` | 60 | 11,759 |
| `app/src/sidepanel` (Chrome side panel) | 3 | 964 |
| `app/src/lib/themes` | 4 | 969 (inside lib) |
| `app/src/App.tsx` | 1 | 880 |
| `app/src/index.css` | 1 | 543 |
| `app/src/main.tsx` | 1 | 57 |

Largest files: `Settings.tsx` 2926, `ChatInput.tsx` 1740, `Message.tsx` 1341, `Sidebar.tsx` 1127, `ProjectView.tsx` 992, `sidepanel/Panel.tsx` 877, `SkillsPage.tsx` 859, `page/Page.tsx` 794, `AppearanceSettings.tsx` 789, `today/TodayPage.tsx` 729, `ConnectorsPage.tsx` 591, `ChatView.tsx` 575, `McpConnectors.tsx` 575, `finance/StockView.tsx` 569, `index.css` 543, `AdminPage.tsx` 515.

---

## 1. Screen / View Routing

### 1.1 `View` type (single source: `app/src/lib/store.ts:631`)

```ts
export type View =
  | "today" | "notes" | "meetings" | "chat" | "settings" | "projects"
  | "analytics" | "plan" | "connectors" | "skills" | "admin"
  | "inbox" | "scheduled" | "crew" | "finance";
```

There is no router library. `view` + `activeChatId` live in the Zustand store; `App.tsx` is one big ternary on `view`. `setView(v)` has a desktop-only redirect table (`SETTINGS_PAGES`): on desktop (`!IS_WEB`) `analytics → settings/usage`, `connectors → settings/connectors`, `skills → settings/skills`; on web they stay standalone pages (the `view` branches remain in `App.tsx`).

Initial view: `localStorage["zwork:start-view"]` — `"today"` on desktop unless set to `"chat"`; `"chat"` on web/demo (`initialView()`, store.ts:1075). Web `/admin` path → `admin`; `/plan` or billing return → `plan`.

| `view` | Rendered component | Notes |
| --- | --- | --- |
| `today` | `components/today/TodayPage.tsx` | Default desktop landing page ("Home") |
| `notes` | `components/notes/NotesPage.tsx` | Local notes |
| `meetings` | `components/meetings/MeetingsPage.tsx` | Local meeting recorder + notes |
| `chat` | `components/ChatView.tsx`, or `Landing` overlay when `activeChatId === null` | `showLanding = view === "chat" && active === null`; Landing stays mounted for a 340 ms fade-out after the first send; `ChatView` hidden while landing is showing |
| `settings` | `components/Settings.tsx` (`SettingsPage`) | Has own sub-nav (`settingsSection` in store) |
| `projects` | `components/ProjectView.tsx` | `activeProjectId` selects project page vs "All projects" grid |
| `analytics` | `components/AnalyticsPage.tsx` | Standalone only on web; desktop redirects to settings/usage |
| `plan` | `components/PlanPage.tsx` | Passed `cloudUser`, `onUserChanged`, `billingReturn` |
| `connectors` | `components/ConnectorsPage.tsx` | Standalone only on web; desktop redirects to settings/connectors |
| `skills` | `components/SkillsPage.tsx` | Standalone only on web; desktop redirects to settings/skills |
| `admin` | `components/AdminPage.tsx` | Web `/admin` (password sign-in); unreachable from desktop UI |
| `inbox` | `components/InboxPage.tsx` | |
| `scheduled` | `components/scheduled/ScheduledTasksPage.tsx` | |
| `crew` | `components/crew/CrewPage.tsx` | AI "crew members" (personas) + group chats |
| `finance` | `components/finance/FinancePage.tsx` | Shown in sidebar only if `showFinance` (localStorage `zwork.sidebar.finance`) is true or the user has finance chats |

Pages are `React.lazy()` + `Suspense` and preloaded via `requestIdleCallback` (`preloadPages`, App.tsx:29-39). Not a real distinction for a native port.

`openChat(id)` sets `view: "chat"` (or keeps `"finance"` if currently on finance with a finance-crew chat), `activeChatId`, `activeProjectId`. `openLanding()` resets to `view:"chat"`, `activeChatId:null`.

### 1.2 Sidebar navigation (`components/Sidebar.tsx`)

Fixed 248 px `<aside>` on the left, part of the "base layer", with a sliding two-pane track (home pane 248 px + project pane 248 px; `framer-motion` x-translate). Sidebar open state persisted in `localStorage["zwork:sidebar-open"]`. Collapsed = width 0 (no rail).

Home pane content:
- **New chat** (`SquarePen`, `Cmd/Ctrl+N`) → `openLanding()`
- **Home** (`House`) → `setView("today")`
- **Inbox** (`Inbox`, unread badge from `inboxUnreadCount`) → `inbox`
- **Notes**, **Meetings**, **Scheduled**, **Crew**, **Finance** (conditional)
- Recording indicator row when a meeting is recording
- Scrollable list (`.scrollbar-none`):
  - **Projects** section with `+` (New project: sets activeProject null, view projects, opens New-project dialog), up to `HOME_PROJECTS` recent/starred projects (`openProject(id)` → view projects + activeProject + sidebarProjectId), and "Start a project"/"All projects" row
  - Chat history grouped into buckets **Today / This week / Earlier** (`bucketFor(updated_at)`), rows with project tag, hover actions (rename/delete/move?)
- Bottom: account/menu popover — avatar/initials, name, "% left" allowance, menu: **Settings** (`Cmd+,`), **Upgrade plan / Plan & billing** (`setView("plan")`), **Usage** (`openSettings("usage")`; web: `setView("analytics")`), **Keyboard shortcuts** (`Cmd+/`), **Help & about** (`openSettings("help")`), **Sign out**.
- Top-right of the window (window-level, not sliding with pane): **Search** button (`Cmd+K`) and **Collapse/Expand sidebar** (`Cmd+\` or `Cmd+S`). On macOS positioned right of traffic lights.

Project pane (`sidebarProjectId != null`): back-to-all-chats button, project chats list, "new chat in project" (`openProject`).

### 1.3 Window-level overlays, modals, secondary windows

Main window (`label: "main"`) shell structure (App.tsx:692-929):
- Base layer (full-window drag region, `bg-paper-sidebar` or translucent tint / native macOS vibrancy) containing `<Sidebar/>`.
- Main pane (`<main>`): `absolute top/right/bottom 5px`, `left: 253px` when sidebar open else `5px`, `rounded-[14px] bg-paper shadow-float`, animated `transition-[left] 200ms ease-out`. Top drag band `h-[38px]` (skipped for active chat, whose ChatView header is the drag region; macOS left margin 86px when sidebar collapsed). Windows draws custom caption buttons top-right (`TitleBar.tsx` `WindowControls`, `usesIntegratedTitleBar()`).
- `OfflineBanner` (store `backendOffline`): warning strip "Running Offline… Reconnect"; auto-retries every 5 s (`api.waitForBackend(2)` then `bootstrap()`).
- `recentUpdateNotice` toast bottom-center ("zWork X.Y. View changelog", dismissible).
- `JoinFromLink` (modal for `zwork://` group invite links), `TrayRecorder` (responds to tray "Record a meeting" event; starts/stops recording or opens meeting notes).
- Window-level overlays outside the pane: `SearchModal` (`Cmd+K`: search chats or run commands), `KeybindingsModal` (`Cmd+/`), `PermissionPrompt` (macOS first-run desktop-control card).
- Fixed window controls top-left (`Search`, sidebar toggle; macOS offset from traffic lights), z-50.

Gates / early-return screens in `App.tsx` (in order):
1. Special windows by Tauri window label (synchronous before hooks): `pilot` → `PilotBar`, `pointer` → `PilotPointer`, `overlay` → `CompanionView` (gated `COMPANION_ENABLED = false` in both `lib/companionBus.ts` and `src-tauri/src/main.rs`), `share` → `ShareWindowApp`, desktop Stripe return path → `DesktopBillingReturn`.
2. Preview modes (`?preview=app|auth|demo`) → `PreviewShell` (dev only).
3. `cloudLoading` → blank `GateScreen`.
4. No cloud user (and not browser dev) → `LoginScreen`.
5. `onboardingDone === false` → `Onboarding`; `null` → blank gate (not skipped in Tauri).
6. Tauri and `!backendReady` → `BootProgress`.
7. Main app.

Secondary OS windows declared in `tauri.conf.json`:

| Label | Size | Purpose |
| --- | --- | --- |
| `main` | 1180×760 (min 860×560), transparent, `titleBarStyle: Overlay`, traffic lights at (20,30), decorations true | Main app |
| `overlay` | 136×124, transparent, borderless, always on top, all workspaces, hidden | Companion bubble (`CompanionView.tsx`) — **disabled** (`COMPANION_ENABLED=false`) |
| `pilot` | 584×80 centered, transparent, borderless, always on top, hidden | Quick control bar (`pilot/PilotBar.tsx`): type/say what you want; "Show me" (guide, draws pointer ring) vs "Do it" (act; asks before risky actions). Global shortcut `Cmd/Ctrl+Shift+Space` |
| `pointer` | 180×80, click-through (`set_ignore_cursor_events(true)`), focusable false | Click-through ring showing where Pilot points (`pilot/PilotPointer.tsx`) |
| `share` | 520×560, borderless, always on top, centered | "Share a Window" picker (`ShareWindowApp.tsx`), pushes selected screenshot to `pendingShareImage` in store → ChatInput attachment |

In-chat modals/components: `QuestionModal.tsx` (ask_question card — in practice ChatView switches the composer into `question` / `permission` mode, see `ChatView.tsx` `composerMode`), permission gate allow/deny card, `TodoPanel` (agent todo list above composer), `ConcurrentWorkBanner`, `groups` sheets (`GroupMembersSheet`, `GroupThread`, `MentionPicker`, `CrewPicker`, `SlashMenu`), `Lightbox`, `ActionCard` (connect-app / open-settings buttons under a reply), `SearchModal`, `useConfirm()` dialogs, `FilePreview`.

Tray menu (`src-tauri/src/main.rs:1902-1930`): "Show zWork" (show+focus main), "Record a meeting" ↔ "Stop and write notes" (shows main, emits `tray-meeting`; label updated via `set_tray_recording` command), "Quit zWork".

Deep links: scheme `zwork://` (tauri-plugin-deep-link + single-instance). `on_open_url` → stores newest link in `pending_link`, shows/focuses main, emits `deep-link`; page calls `take_deep_link` to consume. Used by `crew/JoinFromLink` for group-chat invites. Also `--at-login` arg (autostart): main window starts hidden in tray, scheduler runs.

Global shortcuts: `Cmd/Ctrl+Shift+Space` (Pilot bar, fixed), `Control+Alt+Space` (companion overlay default; user-customizable, saved `localStorage["zwork:overlay-shortcut"]`, re-registered at boot via `register_overlay_shortcut`, read via `get_overlay_shortcut`). App shortcuts in App.tsx: `Cmd+N` new chat, `Cmd+[` leave project, `Cmd+\`/`Cmd+S` toggle sidebar, `Cmd+,` settings, `Cmd+K` search, `Cmd+L` focus composer, `Cmd+ +/-/0` zoom, `Cmd+/` keybindings. Enter send, Shift+Enter newline, `/` at start opens template/slash menu.

Updater: `lib/update.ts` — tries Tauri updater plugin (`check()`), falls back to GitHub Releases API (`https://api.github.com/repos/Ryz3nPlayZ/zWork/releases/latest`) comparing semver. Checked on launch and every 6 h. If newer and not dismissed (`localStorage["zwork:dismissed-update"]`), `UpdateCard` is rendered inside `Landing` (download/install progress or "open release page" for GitHub); after an update, `consumeInstalledUpdateNotice(version)` shows the bottom toast once.

Onboarding (`Onboarding.tsx`, lazy): shown before main app; one screen — pick a first job (optional, seeds `starterDraft` into composer) and a look (theme presets), then `/api/onboard/complete`; skip supported; `localStorage["zwork:onboarding-completed"]`. Server status via `GET /api/onboard/status`.

---

## 2. Screens — Purpose and Key UI Elements

### Core / P0

- **Landing (`Landing.tsx`, 282)** — New-chat home shown inside the chat pane when `activeChatId === null`. Large centered serif greeting (`h1`, 42px light), tagline, full chat composer (same model picker/attachments as ChatInput?), quick suggestion chips, LightRays decorative background, update card. Fades out over the chat when a message is sent.
- **ChatView (`ChatView.tsx`, 575)** — Active conversation. Floating draggable header: chat title (inline rename), project back-link ("back to project"), crew/group header (`GroupHeaderStrip`, `GroupThread` for group chats), history/versions menu (branches: `list/restore/delete`), export chat JSON/Markdown, usage summary popover, token/cost gauge. Scrolling message list (`Message` components) padded by live composer height; empty/error states with Retry / "Open Settings"; group-chat paths; `ConcurrentWorkBanner`. Bottom: `TodoPanel`, then `ChatInput` in `default` / `question` / `permission` mode. Also used `embedded` inside Finance page (no drag header). "Save as a skill" and "Add this to Home as a widget" follow-up actions on finished tasks.
- **ChatInput (`ChatInput.tsx`, 1740)** — Composer. Auto-growing textarea (Enter send / Shift+Enter newline), file attach (paperclip + paste + drag-drop; `/api/uploads`), Share Window button, question/permission card modes, security preset picker (`ask`/`edit`/`plan`/`full`), model picker (`ModelPicker`: hosted tiers zWork / zWork free / Apex, effort selector low→max, provider models, "Your models" manager, backup hint), web-search toggle, crew picker (`CrewPicker`), slash-command/template menu (`SlashMenu`, `lib/templates.ts`), voice dictation (`lib/dictation.ts`, mic button, listening glow), queue-while-busy chips (`steer`/`follow_up`/`next_run`, cancel), editing a sent message, `AllowanceNote`, Stop button, "Send when zWork finishes this task". Very heavy; P0 subset: textarea, send/stop, attachments, model picker, presets, queue optional.
- **Message (`Message.tsx`, 1341)** — One chat message. User bubbles with attachments; assistant timeline from `Message.parts`: `thinking` (collapsible, animated `thinking-orbs` → shimmer text), `narration`, `tool` cards (label, icon, expandable input/result, `ActivityBlocks`), `permission_recovery` card, `card` action cards, text through Markdown pipeline: `react-markdown` + `remark-gfm` + `remark-math` + `rehype-katex` + Prism `SyntaxHighlighter` (`oneLight`/`oneDark`) with copy button, local file links (`FileChip`), images (`ImageCard`, `Lightbox`), fenced ```chart/```mermaid/```ui blocks (`Visuals`), usage footer, per-message actions (copy, regenerate, edit, fork from here, good/bad feedback, speaker avatar in group chats). This is the single most complex component to reimplement.
- **Sidebar** — see §1.2.
- **ModelPicker (`ModelPicker.tsx`, 310)** — Popover for supported model list, effort segmented control, hosted tier descriptions/allowance, team models notice, link to Settings → Models.
- **SearchModal (`SearchModal.tsx`, 304)** — `Cmd+K` overlay: filter chats + built-in commands (new chat, settings, etc.), keyboard navigation.
- **Settings (`Settings.tsx`, 2926 + `AppearanceSettings.tsx` 789 + `settings/SettingsParts.tsx`)** — Left sub-nav + right detail, searchable (`lib/settingsSearch.ts`, `.setting-flash`). Sections (`NAV_GROUPS`): You — **Profile**, **Account**, **Usage & plan**; App — **General**, **Appearance**, **Notifications**, **Keyboard shortcuts**, **Voice**; AI — **Models**, **Memory**; What zWork can use — **Computer access**, **Connected apps**, **Skills**; Data — **Privacy**; **Help & about**. Models section covers provider API keys (catalog from models.dev), custom models, backup models, zWork Router login/status (ChatGPT plan), Ollama pull, local runtimes. Appearance: light/dark/system, 13+ color schemes + custom, wallpapers/gradients, dither, glow, message fonts, translucency, surface-3d, app icon, dock icon. General: start view, language?, open at login, zoom, diagnostics. Usage & plan: monthly spend/limit, MonthUsage charts, plan. Privacy: telemetry, error reports, privacy mask, learn-from-runs. Help: version, update check, logs, reset, redo onboarding. Heavy but P0 subset = Account/Profile, General, Appearance(theme light/dark), Models (providers API keys), Usage basic, Privacy toggles, Help/about.
- **LoginScreen (`LoginScreen.tsx`, 216)** — Cloud auth gate: Google sign-in (desktop → browser OAuth), email/password sign-in & sign-up, access-code redemption, plan tier note; animated background (framer-motion + `LightRays`).
- **Onboarding (`Onboarding.tsx`, 193)** — First job + look picker, serif editorial style (`.onboarding-shell`), framer-motion height morph (`.morph-height`).
- **BootProgress / TitleBar / PermissionPrompt / KeybindingsModal / ErrorBoundary / PreviewShell** — supporting chrome.
- **QuestionModal / ActionCard / TodoPanel / ConcurrentWorkBanner / SlashMenu / FilePreview / ImageCard / Lightbox / AttachmentChip / FileChip / Tooltip / IconButton / Glide / Logo** — shared primitives.

### Domain pages

- **TodayPage (729) + today/{Dashboard 244, Tiles 278, GenUI 228, genuiSpec 153, DraftReply 125, Widgets 102, layout 71}** — "Home" dashboard: date-aware greeting/title, stat tiles (meetings left, jobs today, inbox unread, "Ask zWork anything" input), freeform drag/resize Bento `Dashboard` of tiles, Today data from `GET /api/today` (meetings, waiting-on-you mail threads with `DraftReply` drafts, overnight runs, inbox, schedules, tasks/events, widgets), `GenUI` renders declarative AI-generated tiles (`genuiSpec`), `Widgets` renders backend-generated HTML widget pages in an iframe (`/api/widgets/:id/page`), background/webview widget. Settings: open zWork on Home toggle, auto draft replies, week range. Heavy; P1.
- **InboxPage (460)** — Collection of notifications/results from scheduled tasks and automations (`/api/inbox`). `PageShell` "Inbox", toolbar search/filters, "Needs your OK" section (approve action), `ListGroup`/`ListRow` expandable items with unread state, mark read/all read, done/undo (5 s), delete, show older. P0/P1: badge is polled on boot; page itself P1.
- **NotesPage (273)** — Local markdown notes (`/api/notes`, `/api/notes/:id`): master list + search + editor (title, markdown textarea/preview). P1, self-contained.
- **ScheduledTasksPage (345) + ScheduleModal (241) + WeekView (199) + describe/week helpers** — Recurring agent tasks (`/api/schedules`): natural-language "Describe a task, like listing my unpaid invoices every Monday" quick-create, "Open zWork when you log in" toggle (autostart), Your tasks list rows with day/time summary, week calendar preview, enable switch, Run now, edit modal (interval minutes or daily time + weekdays, crew, only-when-changed), delete, suggested presets. Background scheduler in sidecar posts results to Inbox. P1.
- **ProjectView (992)** — Projects (folders that group chats, instructions, files, memory): "All projects" page (`PageShell`, search, Starred/Other `CardGrid`) + single project page (name/icon/folder, chats in project, instructions/context editor, memory, timeline, files upload/delete, new-project dialog). P1.
- **Artifacts** — No separate artifact panel anymore. Artifacts are (a) files produced by tools shown as `FileChip`s / `ImageCard`s / output images, (b) `action cards` (`ActionCard`), (c) ```chart/```mermaid/```ui` blocks rendered inline in replies (`Visuals.tsx`, `UiBlock.tsx`, `finance/ChartBlock.tsx`, `FinanceShow.tsx`). Legacy `[[ARTIFACT]]` tags are stripped on load. P1 for inline charts/cards; mermaid/ui blocks can be deferred.
- **ConnectorsPage (591) + McpConnectors (575) + ComposioPanel (123)** — Connected apps: Composio catalog search ("Popular for office work"), connected accounts, connect (opens OAuth URL, polls accounts), disconnect; MCP servers management (add/remove/enable/connect, discover/import from other apps). P2.
- **SkillsPage (859) + SkillDoc (210)** — Skills browser/store: installed skills, search skills.sh, browse by category, detail preview, install/remove, pack install with progress. P2.
- **CrewPage (257) + CrewEditor (361) + group chat components** — AI crew members (name, avatar, color, instructions, apps) and group chats with multiple members / shared rooms. Mostly P2 (chat supports `crewId`/`crewIds`).
- **MeetingsPage (444) + Recording (76) + TrayRecorder (46)** — Record meetings (system audio + mic) and get local Whisper transcript + notes; list past meetings, detail editor, in-progress recordings, speech-model download, status polling. Tray "Record a meeting" and `lib/meetingRecorder.ts`. P2.
- **FinancePage (183) + ~20 files** — Markets workbench beside an embedded zWork chat: sub-nav Markets / Stock / Screener / Portfolio / Calendar / Compare, quote polling, candlestick (`lightweight-charts`), recharts charts, command bar, watchlist, practice portfolio, alerts, financials/filings, CSV import. P2 (large, optional).
- **AnalyticsPage (406) + MonthUsage (332) + charts/{TrendChart, BarList, GaugeArc, mono}** — Cloud usage: weekly/5-hour gauges, activity heatmap (past year), past week/month breakdown, provider overview, own-key spend. Desktop normally reaches it as Settings → Usage & plan. P2.
- **PlanPage (460)** — Pricing / subscription: plan cards, annual toggle, Stripe checkout/portal (opens browser), access code redemption, team notice, polls session until plan changes; handles `billingReturn` notice. P2.
- **AdminPage (515) + admin/* (14 files)** — Web-only admin dashboard (overview, users, revenue, growth, finance, health, jobs, live, audit, usage, engagement, status, user activity); password login. **Not needed** for desktop port (unused in Tauri; route only on web `/admin`).
- **MailPage (466, `components/mail/`)** — Gmail reader/sync/drafts. **Hidden/unused**: not in `View`, not imported anywhere; sidecar `mail::ENABLED = false` and `mail::enabled()` gates sync loop. `DraftReply` is reused by Today only.
- **ShareWindowApp (244)** — Standalone "Share a Window" picker (share window). P2.
- **CompanionView (444), PilotBar (304), PilotPointer (52)** — Companion overlay (disabled) and Quick control Pilot (shortcut-driven overlay; sidecar `/api/pilot/*`). Companion dead; Pilot P2.
- **sidepanel/Panel.tsx (877)** — Chrome extension side panel (separate build, not part of Tauri app). Out of scope.
- **DesktopBillingReturn (31), DesktopControlSetup (174), ChatGptPlan (56), MonthUsage, AllowanceNote, Visuals/UiBlock, LightRays, LogoParticles (unused — not imported anywhere; only `three` user), BrandLogos, connectorBlurbs, crew helpers, templates, cards, wallpaper (542), translucency, zoom, update, telemetry, posthog, dictation, notify, windowSync, drag, platform, preview, deepLink, appIcon** — utilities/support.

Stubs/heavy/unused summary: `admin/*` web-only; `mail/*` orphaned; `CompanionView` disabled; `LogoParticles` dead; `sidepanel` separate target; `McpConnectors` reachable inside Connectors page; `PreviewShell` dev-only; `PlanPage`/`AnalyticsPage` mostly cloud-gated.

---

## 3. State Model (`app/src/lib/store.ts`, Zustand `useApp`)

Single store created with `create<AppState>((set, get) => …)` (~2200 lines of actions). No persist middleware; explicit `localStorage` writes. `finance/financeStore.ts` is a separate tiny Zustand store for Finance only.

### Persisted in browser `localStorage` (must become native settings/store for GPUI)

| Key | Meaning |
| --- | --- |
| `zwork:cloud-token` | Cloud Bearer token (`lib/cloud.ts`) |
| `zwork:onboarding-completed` | `"true"` once onboarding done (user) |
| `zwork:start-view` | `"chat"` or default `"today"` |
| `zwork:sidebar-open` | `"true"/"false"` |
| `zwork:sidebar.finance` | `"on"/"off"` Finance sidebar row |
| `zwork:security-preset` | `"ask"|"edit"|"plan"|"full"` |
| `zwork:effort` | `"low"|"medium"|"high"|"xhigh"|"max"` |
| `zwork:cache-version` (`"v2"`), `zwork:cached-chats`, `zwork:cached-summaries` | Offline chat cache (written by subscriber near store.ts:3605) |
| `zwork:login-start-set` | First-run autostart hint flag |
| `zwork:dismissed-update` | Latest dismissed update version |
| `zwork:overlay-shortcut`, `zwork:redo-onboarding` | Overlay shortcut string; redo-onboarding flag |
| `zwork.scheme`, `zwork.theme` | Color scheme id; appearance `"system"|"light"|"dark"` (`lib/theme.ts`) |
| Wallpaper/look keys (`lib/wallpaper.ts`), translucency pref (`lib/translucency.ts`), zoom (`lib/zoom.ts`), app icon (`lib/appIcon.ts`), dictation lang/word fixes, notification prefs | Appearance/device prefs |
| `RETURN_PATH_KEY` (`sessionStorage zwork:return-path`) | web OAuth return path |

Server-persisted settings live in the sidecar (`GET/PUT /api/settings`, `~/.zwork`), not in Zustand persistence: `default_model`, `api_keys`, `provider_config`, `custom_models`, `backup_models`, `profile`, `display_name`, `memory_enabled`, `telemetry_enabled`, `error_reports_enabled`, `learn_from_runs`, `privacy_mask`, `monthly_limit_usd`, `use_claude_code_config`.

### Store fields by domain

**UI / navigation**: `sidebarOpen`, `view`, `settingsSection` (pending focus; `openSettings`, `openAddModel`), `addModelRequested`, `searchOpen`, `keybindingsOpen`, `onboardingDone` (`boolean|null`), `backendReady`, `backendOffline`, `showFinance`, `pendingShareImage`, `focusChatInput` (counter).

**Auth / account**: `user` (`{id,email,name,picture?,tier,coupon_code,team_accepted}` — mirror of cloud user, set by App.tsx `syncStoreUser`), `isLoadingAuth`, `signInWithGoogle`, `signOut`. Cloud user itself lives in App.tsx `useState<CloudUser|null>` (not store).

**Backend data**: `providers` (`ProvidersResponse` — credentials, default_model, models[]), `integrations`, `composioStatus`, `composioAccounts`, `composioApps`, `settings` (`SettingsPublic`), `chatSummaries` (`ApiChatSummary[]`, filtered `kind !== "automation"`), `me` (`MeResponse`), `userMdContent`.

**Composer / harness**: `model` (selected model id; auto-picked from available), `webSearch`, `planMode`, `autoApproveDestructive`, `webSearchEnabled`, `securityPreset` (sets those three), `effort`, `extensionConnected/extensionOutdated/extensionVersion/extensionWantedVersion/extensionUpdate` (Chrome bridge status, polled every 30 s), `draftInject`, `starterDraft`, `editing` (`EditingMessage|null`).

**Chats**: `chats: Record<string, Chat>`, `activeChatId: string|null`, `_abort: AbortController|null`, `subagents: SubagentTask[]`. `Chat` = `{id,title,updatedAt,messages,status?,working?,error?,activities,needsSetup?,limitReached?,lastUserMessage?,todos?,todoPanelOpen?,pendingQuestion?,projectId?,crewId?,crewIds?,replying?,groupBusy?,queuedItems?}`. `Message` = `{id,role,parts: MessagePart[],content,createdAt,providerLabel?,resolvedModel?,upstreamProvider?,backupNote?,spendNote?,usage?,speaker?,activities?,attachments?,feedback?}`; `MessagePart` = text | thinking | narration | tool{id,tool,label,icon,input,result,ok,done,pendingGate?,card?} | permission_recovery. Streaming reducer helpers: `appendTextPart`, `appendThinkingPart`, `demoteTrailingTextToNarration`, `replaceTextParts`, `normalizeToParts`, `partsToText`.

Actions: `bootstrap`, `refreshChats`, `refreshProviders`, `refreshSettings`, `refreshIntegrations`, `refreshComposio`, `refreshMe`, `openLanding`, `openChat`, `deleteChat`, `renameChat`, `moveChatToProject`, `send`, `sendWhileBusy`, `cancelQueued`, `setQueueModes`, `retry`, `regenerateMessage`, `flagBadResponse`, `startEditMessage/cancelEditMessage/editAndResend`, `forkFromMessage`, `restoreBranch`, `deleteBranch`, `stop`, `answerQuestion`, `resolveGate`, `markCardAnswer`, `closeTodoPanel/toggleTodoPanel`.

**Projects**: `projects`, `activeProjectId`, `sidebarProjectId`, `newProjectOpen`, `projectInstructionsRequest`, actions `refreshProjects`, `createProject`, `updateProject`, `deleteProject`, `openProject/setActiveProject/setSidebarProject`.

**Crew / rooms**: `crew`, `crewLoading`, `crewError`, `newChatCrewId`, `financeFocus`, `rooms: Record<string, RoomLink>`, `groupSheet`, actions fetch/create/update/delete crew, `setChatCrew`, `startGroupChat`, `sendGroup`, `answerGroup`, `addGroupMember/removeGroupMember`, `loadRooms`, `shareChat`, `joinRoom`, `leaveRoom`, `removePerson`, `openGroupSheet`, `followGroup` (polling loop in `startGroupPoll`).

**Tasks / calendar**: `tasks: Task[]`, `events: CalendarEvent[]` + CRUD (`fetchTasks/addTask/updateTask/updateTaskColumn/deleteTask/fetchEvents/addEvent/deleteEvent`).

**Scheduled / Inbox**: `scheduledTasks: ScheduledTask[]`, `inboxItems: InboxItem[]`, `inboxUnreadCount`, actions `fetchSchedules/createSchedule/updateSchedule/deleteSchedule/runScheduleNow`, `fetchInbox/markInboxRead/markAllInboxRead/deleteInboxItem/deleteInboxItems/setInboxDone`. (Inbox/scheduled polled by pages and seeded at bootstrap.)

**Bootstrap** (store.ts:1865): waits `/api/health` up to 60 attempts (`waitForBackend`), sets `backendReady`/`backendOffline`; offline path hydrates cached summaries/chats from localStorage. Online: `fetchCloudSession()`, `syncManagedRouterToken()`, then parallel refresh of providers, settings, integrations, composio, chats, me, projects, crew, rooms, inbox, schedules, tasks, events, onboard status. On first login seed `LOGIN_START_KEY`. `refreshSettings` runs managed-router migration (`needsManagedRouterMigration` → writes `api_keys.zwork_router = cloud token`, `provider_config.zwork_router.base_url = https://api.tryzwork.app/api`, `default_model = "zwork-auto"`, upserts hosted models `zwork-auto`/`zwork-free`/`zwork-apex` as custom OpenAI-shape models with credential `zwork_router`). `syncTeamModels` adds/removes `zwork-team-*` custom models.

**Streaming `send()`** (store.ts:2644+): optimistic temp chat id `tmp_<uid>` when no active chat (or `activeChatId`) → append user `Message` and empty assistant placeholder → `streamChat(body, onEvent)` → switch over every `StreamEvent` mutating `chats[localId]` (chat id reconciliation on `chat`, deltas/thinking, tool parts, permissions, subagents, queue, card, todo, errors, spend, usage, done/end). 5-minute silence watchdog (`SILENCE_MS`) aborts. On abort/stop calls `api.stopChat`. `resume` option re-attaches to a live run after reload.

---

## 4. Backend Contract

### 4.1 Ports / hosts / clients

- Local sidecar `rwork-backend`: `http://127.0.0.1:8787` (`ZWORK_HOST` default `127.0.0.1`, `ZWORK_PORT` default `8787`; e2e uses `8799`). Tauri production frontend uses absolute `http://127.0.0.1:8787`; vite dev (port `1420`, strictPort, `ZWORK_VITE_PORT`) proxies `/api` → `127.0.0.1:${ZWORK_PORT||8787}` and injects `x-zwork-token` if `ZWORK_SIDECAR_TOKEN` set. Chrome extension pairs once and uses its own key.
- Cloud API: `https://api.tryzwork.app` (Caddy in web mode proxies `/api/*`; browser `IS_WEB` calls it directly with `credentials: include`). Frontend direct cloud calls in `lib/cloud.ts`; sidecar calls cloud for the managed router credential (`base_url https://api.tryzwork.app/api`, OpenAI-shape `/v1/...`, bearer = cloud token) and for rooms sync.
- Other external: PostHog (`lib/posthog.ts`), GitHub releases API, `https://skills.sh`-style store via sidecar, Composio OAuth URL returned by sidecar, Google OAuth/Stripe via browser.

### 4.2 Sidecar auth token flow & spawn mechanism (`app/src-tauri/src/main.rs`)

**Sidecar token**: Tauri host mints a random per-run token at launch (`SidecarToken` managed state, UUID) → passed to child env `ZWORK_SIDECAR_TOKEN` → frontend invokes Tauri command `get_sidecar_token` (cached promise `getSidecarToken()` in `api.ts:54`) → every local request carries `x-zwork-token: <token>`; `streamChat` also sends `x-zwork-app-version`, `x-zwork-os`, and optional `x-zwork-run-id`, `x-zwork-chat-id`, `x-zwork-project-id`. Sidecar middleware `require_sidecar_token` returns 401 unless header matches. Exemptions: `/api/extension/pair`; `GET /ws` with `?key=` extension key; `GET` widget page routes and html `page` routes; extension panel routes authenticated with `x-zwork-ext-key`. CORS allowlist: `tauri://localhost`, `http(s)://tauri.localhost`, `chrome-extension://*`, and dev origin `ZWORK_DEV_ORIGIN` (`http://127.0.0.1:1420` in debug). Body limit 100 MB (`MAX_BODY_BYTES`), dictation route 64 MB. In dev without `ZWORK_SIDECAR_TOKEN`, sidecar mints a throwaway token (all calls 401).

**Spawn/monitor** (`start_packaged_backend`, `spawn_backend`, `ensure_backend`, `restart_backend`):
- `app.shell().sidecar("zwork-backend")` (tauri-plugin-shell; `bundle.externalBin = ["binaries/zwork-backend"]`, source crate `sidecar-rust`, binary name in Cargo is `rwork-backend` / product `zwork-backend`).
- Env: `ZWORK_RESOURCES` (resource dir, for bundled zWork-Skills), `PYTHONUNBUFFERED=1`, `PYTHONUTF8=1`, `PYTHONIOENCODING=utf-8`, `ZWORK_HOME` (`zwork_sidecar_home()`), debug only `ZWORK_DEV_ORIGIN=http://127.0.0.1:1420`, `ZWORK_SIDECAR_TOKEN`. cwd = `<ZWORK_HOME>/workspace`. Before spawn removes stale `<ZWORK_HOME>/state/backend.pid`.
- Uses `CommandChild`/`CommandEvent` stream: stdout/stderr appended to `backend.log`; on stream close (if it's still the current child) schedules respawn `respawn_plan`: delays `[1s, 5s, 30s]` (`RESPAWN_DELAYS`), crash counter resets after living ≥ 120 s; after 3 quick crashes stays down until window asks. `respawn_after` skips if quitting / another child exists / health probe says healthy; else `kill_stale_on_port(8787)` (Windows `taskkill /F /IM zwork-backend.exe`; Linux `fuser`; macOS `lsof -ti :PORT` filtered by `zwork-backend`) then spawn.
- Stop path: `save_before_stop` POSTs `http://127.0.0.1:8787/api/live-replies/save` (2 s timeout) before killing; Windows kills process tree via `taskkill /T /F /PID` (so connectors/node/cua-driver children die).
- Health: raw TCP HTTP/1.0 `GET /api/health` with `x-zwork-token` to `127.0.0.1:8787`, 5 s timeout; result `Healthy | Busy | Down` (Busy = port accepts but no answer). `ensure_backend` leaves healthy/busy alone, restarts down; `restart_backend{force}` skips health if forced.
- Frontend side: `localFetch` calls `waitForBackendReady(6)` then attaches token; `waitForBackendReady(attempts)` health-polls with backoff (500 ms then 1500 ms) and invokes `ensure_backend` on attempt 1 and every 15; `bootstrap` waits up to 60 attempts. On stream failure before any event: `restart_backend{force:false}`; after 5 retries: `restart_backend{force:true}`.
- Child processes sidecar manages: Python+Node managed runtime (`~/.zwork/runtime`, uv + Python 3.12 venv with doc libs + Node 22; `/api/runtime`), MCP servers (`npx`/`uvx`), `cua-driver` desktop control helper, browser bridge ws.

### 4.3 Cloud auth flow (frontend `lib/cloud.ts`)

1. **Desktop Google**: `invoke("begin_desktop_auth", { startUrl: "https://api.tryzwork.app/api/desktop/auth/start" })` → Rust binds `127.0.0.1:0`, adds `?port=<p>&nonce=<n>`, opens system browser via `app.shell().open`; cloud does Google OAuth then redirects browser to `http://127.0.0.1:<p>/?code=…&nonce=…`; Rust answers with branded HTML (`auth_page.rs`), verifies nonce, returns `code`. Frontend then `POST /api/desktop/auth/exchange {code}` (no auth) → `{token, user: CloudUser}` → stored `localStorage["zwork:cloud-token"]` and fires `zwork:cloud-auth-changed` → App refetches `GET /api/session` (Bearer) and updates store user; `syncManagedRouterToken()` pushes token into sidecar as `api_keys.zwork_router`.
2. **Desktop email**: `POST /api/desktop/auth/email/sign-in {email,password}` → `{token,user}`; sign-up `POST /api/desktop/auth/email/sign-up {name,email,password,callback_url}` → `{ok, verification_required, message}`.
3. **Session check**: `GET /api/session` with `Authorization: Bearer <token>` (10 s timeout) → `CloudUser` (401/403 clears token). Web uses Better Auth cookie instead (`GET /api/auth/web/google?callbackURL=…`, `POST /api/auth/sign-out`, and `?token=` OAuth callback param handler).
4. **Logout**: `POST /api/desktop/auth/logout` (Bearer), then clear token.
5. **Token forwarding**: sidecar's zWork Router requests use this cloud token as the `zwork_router` API key; hosted model ids `zwork-auto`, `zwork-free`, `zwork-apex`.

`CloudUser`: `{user_id,email,name,tier:"free"|"pro"|"max",access_code?,coupon_code?,stripe_customer_id?,subscription_id?,subscription_status?,subscription_price_id?,subscription_current_period_end?,created_at,updated_at,team_access?,team_accepted?,team_models?:[{id,name}]}`.

### 4.4 Cloud endpoints called by frontend (`https://api.tryzwork.app`)

| Method | Path | Body / response |
| --- | --- | --- |
| GET | `/api/session` | → `CloudUser` |
| POST | `/api/desktop/auth/exchange` | `{code}` → `{token, user}` (no auth) |
| POST | `/api/desktop/auth/email/sign-in` | `{email,password}` → `{token,user}` |
| POST | `/api/desktop/auth/email/sign-up` | `{name,email,password,callback_url}` → `{ok,verification_required,message}` |
| POST | `/api/desktop/auth/logout` | → 204 |
| POST | `/api/team/redeem` or `/api/dev/redeem-coupon` | `{code}` → `CloudUser` (team- prefix → team) |
| POST | `/api/team/accept` | → `CloudUser` |
| GET | `/api/analytics/summary` | → `AnalyticsSummary` (usage, limits, past_week/month/year, gateway status) |
| POST | `/api/billing/checkout` | `{annual,tier,success_url,cancel_url}` → `{url}` |
| POST | `/api/billing/portal` | `{return_url}` → `{url}` |
| GET | `/api/auth/web/google?callbackURL=` | web browser navigation (desktop not used) |
| POST | `/api/auth/sign-out` | web only |

Sidecar → cloud: managed router `https://api.tryzwork.app/api` (OpenAI shape custom model `zwork_router`), rooms sync, ChatGPT-plan/other gateway calls.

### 4.5 Local sidecar endpoints called by the frontend (`lib/api.ts`)

All under `http://127.0.0.1:8787`, header `x-zwork-token`. `localFetch` returns `Response`; `j()` throws on non-2xx.

**Health / identity / meta**
- `GET /api/health` → `{ok, version}` (no token needed? still sent)
- `GET /api/me` → `MeResponse {name, os, cwd}`
- `POST /api/telemetry/event` `{…}`
- `GET /api/commands` → `{commands:[…]}` (slash commands / templates)
- `GET /api/usage/month` → `UsageMonth`
- `GET /api/lessons` → `{path,count}`; `DELETE /api/lessons`
- `POST /api/logs/send`; `POST /api/logs/open`; `POST /api/errors/render`; `GET /api/activity-logs`

**Settings / providers / models**
- `GET /api/settings` → `SettingsPublic`; `PUT /api/settings` partial `{api_keys?, provider_config?, default_model?, …}`
- `GET /api/providers` → `ProvidersResponse {credentials, default_model, models:[{id,name,subtitle?,shape,credential,model_id,configured,synthesized,…}]}`
- `GET /api/providers/catalog` → `{providers: CatalogProvider[]}`; `GET /api/providers/catalog/:id` → models list (§ models.dev)
- `GET /api/custom-models`; `POST /api/custom-models` (upsert `{id?,name,shape,credential,model_id,base_url_override?}`); `DELETE /api/custom-models/:id`
- `GET /api/chatgpt` → `ChatGptPlanStatus`; `POST /api/chatgpt/sign-in` → `{url}`; `POST /api/chatgpt/sign-out`
- `POST /api/ollama/models`; `POST /api/ollama/pull` (streamed progress `OllamaPullProgress`; body `{model}`)
- `GET /api/runtime` → `{status: RuntimeStatus, dir}`; `POST /api/runtime` → `{status}` (install managed Python/Node)

**Onboarding / memory / user profile**
- `GET /api/onboard/status` → `OnboardingStatus`; `POST /api/onboard/skip`; `POST /api/onboard/complete` `OnboardingPayload`
- `GET /api/memory` → `{enabled,folder,entries}`; `POST /api/memory` add; `PUT /api/memory` update; `DELETE /api/memory?id=`
- `GET /api/user-md` → `{content}`; `PUT /api/user-md` `{content}`

**Chats (local durable run engine)**
- `GET /api/chats` → `{chats: ApiChatSummary[]}`
- `POST /api/chats` create; `GET /api/chats/:id?from=<n>` → `ApiChat {id,title,created_at,updated_at,messages: ApiMessage[],from?,running?,crew_id?,crew_ids?,replying?,group_busy?,project_id?}`; `PATCH /api/chats/:id` (rename / move project); `DELETE /api/chats/:id`
- `POST /api/chat/stream` — **SSE**, body `{chat_id?, run_id?, message, model?, artifact_mode?, project_id?, crew_id?, plan_mode?, auto_approve_destructive?, attachments?: [{client_id?,name,path,data_url?,mime,kind}], web_search_enabled?, effort?, history?: [{role,content}], resume?, resume_after?, screen_context?, card_answer?: {card_id,value}}`. Response `text/event-stream`; frames separated by blank lines, each payload line `data: <json>`; events carry optional `seq` number. See §4.6 for event list.
- `GET /api/chats/:id/run/live?after=<seq>` — SSE re-attach to a live/durable run; first event `run_state{live, run_id?, cursor?, started_at?}`; if `live:false` no run. Frontend uses it for `resume` and after dropped streams (retries up to 5 with 1 s sleep).
- `POST /api/chats/:id/stop`; `POST /api/chats/:id/steer`; `POST /api/chats/:id/follow-up`; `POST /api/chats/:id/next-run`; `GET /api/chats/:id/queue`; `POST /api/chats/:id/queue/:entry_id/cancel`; `PUT /api/chats/:id/queue/mode` `{steering?,followUp?}`; `GET /api/chats/:id/usage`
- `POST /api/chats/:id/answer-question`; `POST /api/chats/:id/cards/:card_id`; `GET /api/chats/:id/gates`; `POST /api/chats/:id/gate/:gate_id/approve`; `POST /api/chats/:id/gate/:gate_id/reject`
- `PATCH /api/chats/:chatId/messages/:messageId`; `POST …/messages/:messageId/truncate`; `POST …/messages/:messageId/rewind`; `POST /api/chats/:id/fork`; `GET /api/chats/:id/branches`; `POST|DELETE /api/chats/:id/branches/:branchId`
- Group: `POST /api/chats/:id/group/send`; `POST /api/chats/:id/members`; `DELETE /api/chats/:id/members/:crew_id`
- Internal: `POST /api/live-replies/save` (Tauri host before stop)
- Web-only variants (`IS_WEB`): `GET/POST /api/web/chats`, `GET/DELETE /api/web/chats/:id`, `POST /api/web/chats/:id/messages`, router `POST /api/v1/chat/completions` (or `/api/v1/messages`) streamed OpenAI SSE, demo `POST /api/demo/chat`.

**Projects**
- `GET /api/projects` → `{projects}`; `POST /api/projects`; `PATCH /api/projects/:id`; `DELETE /api/projects/:id?delete_chats=true`
- `GET|PUT /api/projects/:id/context`; `GET|PUT /api/projects/:id/memory`; `GET /api/projects/:id/timeline`; `GET|POST /api/projects/:id/files`; `DELETE /api/projects/:id/files/:filename`

**Files / uploads / tools**
- `POST /api/uploads` (multipart/base64 accepted; returns `UploadedFile`); `GET /api/uploads`; `GET /api/uploads/:filename`
- `POST /api/files/open` `{path}`; `POST /api/files/stat`; `POST /api/files/output-image`; `POST /api/files/page` → `{id}`; `GET /api/files/page/:page_id/…`; `GET /api/files/activity-logs` (path in logout)
- `POST /api/screenshot`; `POST /api/run-python`; `POST /api/export/docx` `{content,title}` → base64 data URL; `POST /api/export/pdf`; `POST /api/refactor`; `POST /api/scrape` `{url}`; `POST /api/telegram/send`

**Crew / rooms (shared group chats)**
- `GET /api/crew` → `CrewMember[]`; `POST /api/crew`; `PATCH /api/crew/:id`; `DELETE /api/crew/:id`
- `GET /api/rooms` → `RoomLink[]`; `POST /api/rooms/share` `{chat_id}` → `{link}`; `POST /api/rooms/join` `{code}`; `POST /api/rooms/:chat_id/leave`; `POST /api/rooms/:chat_id/remove` `{user_id}`; `POST /api/rooms/:chat_id/send` `{text}`; `GET /api/rooms/stream` (SSE; sidecar rooms.rs)

**Scheduled tasks / Inbox**
- `GET /api/schedules` → `{tasks: ScheduledTask[]}`; `POST /api/schedules` `{title,prompt,interval_minutes?,daily_time?,daily_weekdays?,enabled?,crew_id?,only_when_changed?}`; `PATCH /api/schedules/:id`; `DELETE /api/schedules/:id`; `POST /api/schedules/:id/run`
- `GET /api/inbox?unread=true` → `{items: InboxItem[]}`; `PATCH /api/inbox/:id` (read); `POST /api/inbox/all-read`; `POST /api/inbox/:id/approve`; `DELETE /api/inbox/:id`; `POST /api/inbox/done` `{ids,done}`; `POST /api/inbox/delete` `{ids}`

**Notes / Meetings / Dictation**
- `GET /api/notes?q=` → `{notes: NoteSummary[]}`; `POST /api/notes`; `GET /api/notes/:id` → `{ok,note?,error?}`; `PUT /api/notes/:id`; `DELETE /api/notes/:id`
- `GET /api/meetings?q=` → `{meetings: NoteSummary[]}`; `GET /api/meetings/status` → `MeetingsStatus`; `POST /api/meetings/start` → `{ok,id?,error?}`; `GET /api/meetings/:id`; `PUT /api/meetings/:id`; `DELETE /api/meetings/:id`; `POST /api/meetings/:id/audio` (application/octet-stream PCM); `POST /api/meetings/:id/stop`; `POST /api/meetings/:id/process` (retry); `POST /api/meetings/model` (download whisper)
- `GET /api/dictation/status` → `SpeechModel`; `POST /api/dictation/warm`; `POST /api/dictation/transcribe?lang=&words=` (audio body; 64 MB limit)

**Mail (hidden: `mail::ENABLED=false`; endpoints exist)** — `GET /api/mail/status`, `POST /api/mail/connect`, `/disconnect`, `/sync`, `/clear`, `GET /api/mail/messages?…`, `GET /api/mail/threads/:thread_id`

**Today / Widgets**
- `GET /api/today?refresh=1` → `TodayResponse {meetings, waiting, overnight, inbox…, widgets?, settings?}`; `PUT /api/today/settings`; `POST /api/today/waiting/:thread_id/draft`; `POST /api/today/waiting/:thread_id/dismiss`; `PATCH /api/today/drafts/:item_id`; `POST /api/today/prep` `{meeting}`
- `GET /api/widgets` → `{widgets}`; `GET /api/widgets/:id/page?v=<version>&scheme=<light|dark>` (HTML page, no token required); `PUT /api/widgets/:id/state`; `DELETE /api/widgets/:id`

**Connectors / Integrations / MCP / Skills**
- `GET /api/integrations`; `GET /api/composio/status`; `POST /api/composio/config`; `GET /api/composio/accounts`; `POST /api/composio/connect` `{app}` → `{url}`; `POST /api/composio/disconnect`; `GET /api/composio/apps`; `GET /api/composio/catalog`
- `GET /api/mcp/servers` → `{servers, config_path}`; `POST /api/mcp/servers`; `DELETE /api/mcp/servers/:name`; `POST /api/mcp/servers/:name/enabled`; `POST /api/mcp/servers/:name/connect`; `GET /api/mcp/tools`; `GET /api/mcp/discover`; `POST /api/mcp/import`
- `GET /api/skills` → `{skills: SkillMeta[]}`; `GET /api/skills/store/shelf`; `GET /api/skills/store/browse?category=`; `GET /api/skills/store/search?q=`; `GET /api/skills/store/detail?id=`; `POST /api/skills/store/install`; `POST /api/skills/store/pack/install`; `GET /api/skills/store/pack/progress`; `POST /api/skills/store/remove`

**Desktop control / Chrome bridge / Quick control (Pilot)**
- `GET /api/desktop/status`; `POST /api/desktop/permissions/grant`; `GET /api/desktop/windows`; `POST /api/desktop/windows/:window_id/screenshot`
- `GET /api/browser-bridge/status`; `GET /api/extension/pair-code`; `GET /api/extension/folder`; `POST /api/extension/pair`; WebSocket `/ws` (extension)
- `POST /api/pilot/run` (stream of `PilotEvent`s — frames with `data:`), `POST /api/pilot/stop`, `POST /api/pilot/answer` `{id,allow?}`

**Tasks / events (Today planner)**
- `GET /api/tasks` → `{tasks}`; `POST /api/tasks`; `PATCH /api/tasks/:id`; `DELETE /api/tasks/:id`; `PATCH /api/tasks/:id/column`
- `GET /api/events` → `{events}`; `POST /api/events`; `DELETE /api/events/:id`

**Finance (all local, some proxy public data)**
- `GET /api/finance/quotes?symbols=a,b`; `/chart?symbol=&range=`; `/search?q=`; `/news?q=&symbol=`; `/profile?symbol=`; `/earnings?symbol=`; `/ownership?symbol=`; `/calendar?range=`; `/universe`; `/statements?symbol=&range=`; `/filings?symbol=`; `/financials?symbol=`; `GET|PUT /api/finance/watchlist`; `GET|PUT /api/finance/portfolio`; `GET /api/finance/practice`; `POST /api/finance/practice/order`; `DELETE /api/finance/practice/order/:id`; `POST /api/finance/practice/reset`; `GET|POST /api/finance/alerts`; `DELETE /api/finance/alerts/:id`

### 4.6 SSE stream format and `StreamEvent` union (`api.ts:2135`)

`POST /api/chat/stream` returns `text/event-stream`. The reader splits on `\n\n`, for each frame iterates lines starting with `data:`, `JSON.parse`s the payload. Providers' SSE is normalized by the sidecar's harness (`sidecar-rust/src/harness/sse.rs`, `runtime/events.rs`). Every event may include `seq: number` (bus sequence for replay/reattach). Terminal events: `done`, `end`; server failure: `error`. If stream closes with neither, client throws "Stream closed before terminal event." and enters recovery (re-attach via `/run/live?after=lastSeq`, or retry up to 5, then force restart).

Client-handled events (`store.ts` `send()` switch):
- `chat {id,title}` — server-assigned chat id/title; reconcile `tmp_` id.
- `status {text}` — status line ("Thinking", "Reconnecting…").
- `delta {text}` — append text to trailing `text` part (assistant bubble).
- `thinking_delta {text}` / `thinking_end` — thinking part.
- `meta {provider, resolved_model, upstream_provider?}` — model labels (whitelabeled via `whitelabelModelName`).
- `backup_model {text, from, to}` — backup model note.
- `spend_warning {text}` / `spend_limit {text}` — monthly limit notices.
- `activity {id, label, icon?, done?, tool_use_id?}` — tool activity chip (legacy/generic).
- `tool_use {id, name, input?}` — open a tool part; demotes trailing text to `narration`. `tool_progress {tool_id, label}`; `tool_result {tool, ok, message, tool_use_id?}`; `tool_start {tool, input?}`; `tool_complete {tool, ok, message}`.
- `permission {tool, risk:"safe"|"sensitive"|"destructive", reason, blocked, gate_id?, tool_use_id?}` — sets `pendingGate` on tool part → composer permission card; resolved via approve/reject endpoints.
- `permission_recovery {tool_use_id?, kind?, message}` — warning card opening Settings → Computer access.
- `ask_question {chat_id, question_id?, question, options[]}` — sets `chat.pendingQuestion` → composer question card (QuestionModal); answered via `/answer-question`.
- `card {tool_use_id, card}` — action card under a tool part (`lib/cards.ts`).
- `todo_update {todos:[{id,content,status:"pending"|"in_progress"|"completed"}]}` — agent todo panel.
- `usage {prompt_tokens?, completion_tokens?, total_tokens?, cost_usd?}` — per-message usage.
- `compaction {status:"complete"|"failed", before_chars?, after_chars?, model?, error?}`.
- Subagents: `subagent_started {task_id, description}`, `subagent_progress {task_id, status}`, `subagent_delta {task_id, text}`, `subagent_activity {task_id, event: StreamEvent}`, `subagent_done {task_id, result?, error?}`.
- Queue: `queue {items: QueuedItem[]}` where `QueuedItem {entry_id, kind:"steer"|"follow_up"|"next_run"|"write", text}`; `queued {entry_id}`; `user_message {text, assistant_id?}` (consumed queued message rotates the assistant bubble).
- `message_ids {user?, assistant?}` — swap temp message ids for server ids.
- `run_state {live, run_id?, cursor?, started_at?}` — header event on `/run/live`.
- `heartbeat` — ignored (keeps stream alive).
- `error {text}`, `needs_setup`, `done`, `end`.
- Client-side only: `connection_lost` (emitted by `streamChat` before retrying; triggers offline banner check).

SSE consumption details: 5-minute silence watchdog re-armed on every event; abort via `AbortController` → `stop` endpoint; `sendWhileBusy` uses steer/follow-up/next-run; on reload `resume` attaches with `resume_after` = loaded text length.

### 4.7 Tauri commands (must be replaced by native Rust in GPUI)

`open_external(url)`, `choose_folder(start_in)`, `save_text_file(name,text)`, `notify(title,body,sound?)`, `log_event(msg)`, `set_app_icon(variant)`, `ensure_backend()`, `restart_backend(force)`, `begin_desktop_auth(start_url)`, `open_macos_privacy_pane(pane)`, `list_windows_native()`, `capture_window_native(window_id)`, `screen_capture_preflight()`, `request_screen_capture()`, `register_overlay_shortcut(shortcut_str)`, `get_overlay_shortcut()`, `get_sidecar_token()`, `get_launch_at_login()`, `set_launch_at_login(enabled)`, `dictation_start(lang, session)`, `dictation_stop(session)`, `take_deep_link()`, `set_tray_recording(recording)`. Events emitted to webviews: `deep-link`, `tray-meeting`, `companion-summon` (overlay). Window labels are how the frontend selects overlay/pilot/pointer/share.

---

## 5. Design Tokens

Source of truth: `app/src/index.css` (`:root` / `:root.light`, `:root.dark`) + `app/tailwind.config.js`; mirrored in `design.md`. Tokens are RGB triplets consumed as `rgb(var(--x) / <alpha>)`. Named Tailwind colors: `paper` (DEFAULT/soft/raised/sunken/sidebar), `ink` (DEFAULT/soft/muted/faint), `line` (DEFAULT/soft/strong), `accent`, `edge` (DEFAULT .10 / strong .20 / muted .06 of `--border-overlay`), `scrim` (black), `state` (`hover` = ink/0.06, `selected` = ink/0.10), `chart-1..5`, `success`/`success-fg`, `warning`/`warning-fg`, `error`/`error-fg`, `info`/`info-fg`.

### Colors (light / dark)

| Token | Light RGB | Dark RGB |
| --- | --- | --- |
| `--paper` | 242 240 232 | 22 22 24 |
| `--paper-soft` | 238 236 228 | 26 26 29 |
| `--paper-raised` | 234 232 224 | 31 31 34 |
| `--paper-sunken` | 246 244 236 | 18 18 20 |
| `--paper-sidebar` | 236 234 226 | 20 20 22 |
| `--ink` | 48 46 40 | 236 236 234 |
| `--ink-soft` | 80 76 68 | 213 213 211 |
| `--ink-muted` | 106 102 93 | 160 160 157 |
| `--ink-faint` | 155 150 138 | 108 108 106 |
| `--line` | 218 214 202 | 45 45 49 |
| `--line-soft` | 228 224 212 | 40 40 44 |
| `--line-strong` | 200 196 184 | 62 62 66 |
| `--accent` | 48 46 40 | 236 236 234 |
| `--shadow` | 30 28 24 | 0 0 0 |
| `--border-overlay` | 0 0 0 | 255 255 255 |
| `--success` / `-fg` | 16 185 129 / 255 255 255 | 52 211 153 / 0 0 0 |
| `--warning` / `-fg` | 245 158 11 / 48 46 40 | 251 191 36 / 0 0 0 |
| `--error` / `-fg` | 239 68 68 / 255 255 255 | 248 113 113 / 0 0 0 |
| `--info` / `-fg` | 59 130 246 / 255 255 255 | 96 165 250 / 0 0 0 |
| `--chart-1..5` | 58 109 176 · 200 96 42 · 35 151 124 · 168 125 12 · 138 92 192 | 91 147 221 · 224 118 60 · 47 179 147 · 186 140 42 · 168 133 224 |

Notes: light surface hierarchy is inverted on purpose (OpenCode mirror rule): `paper-raised` is darker than `paper`, `paper-sunken` is lightest. Charts always use `chart-1..5` in fixed order (blue, terracotta, teal, ochre, violet), never status colors, never as text. Hover/selected fills are ink overlays (`state-hover` 6%, `state-selected` 10%). Borders on floating surfaces use `.hairline` (`color-mix(currentColor 12%)`).

**Color schemes** (`lib/themes/`): Parchment (default, token set above), Catppuccin Latte/Frappe/Macchiato/Mocha, Dracula, GitHub, Atom One, Tokyo Night, Gruvbox (light+dark), Nord, Solarized (light+dark), Aura, Monokai, plus user "custom" scheme (`lib/themes/custom.ts`). Each scheme defines a `TokenSet` of the 22 tokens (paper*, ink*, line*, accent, shadow, success/fg, warning/fg, error/fg, info/fg) for light and/or dark variants; single-variant schemes force the mode. Persisted `zwork.scheme` + `zwork.theme` (`system|light|dark`).

**Wallpapers / looks** (`lib/wallpaper.ts`): `Look` = gradient preset or image (max 3 saved), fade direction, dither pattern (2/4/8 Bayer), glow style (`auto|rainbow|accent|ocean|sunset|forest|candy|ice|gold`), message fonts, pane transparency `--pane-alpha` (default 0.85) and `--pane-blur` (24px), applied via `html.has-wallpaper` rules. `html.sidebar-translucent` adds macOS vibrancy / blur fallback; `html.surface-3d` adds lit-edge inset shadows; `data-density="terminal"` tightens Finance. For the GPUI port these are P2 polish.

### Typography

- Sans: **Inter Variable** (bundled via `@fontsource-variable/inter`), fallback Inter, ui-sans-serif, -apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif. `body` uses `font-feature-settings: "ss01","cv11"`, antialiased. Bundle Inter TTF/OTF in GPUI.
- Serif ("editorial"): **Instrument Serif** (`app/public/fonts/instrument-serif-regular.woff2`, `-italic.woff2`) — onboarding (`.onboarding-shell` forces it everywhere), Landing greeting `h1` 42px light, Plan "Pricing" 42px bold, Login heading.
- Mono: `--font-mono`: "SF Mono", ui-monospace, Menlo, Monaco, Consolas, "Liberation Mono", monospace (code blocks, kbd, shortcuts).
- Type scale (`design.md`): Page title `22px semibold tracking-tight text-ink`; page subtitle `13px text-ink-muted`; section heading `13px semibold` (count in `ink-faint`); card title `14px semibold`; body `13px ink-muted`; caption/label `12px` or `11px ink-faint`; buttons `12.5px`, height 32px (`h-8`), `rounded-lg px-3`; nav items `13px`; sidebar section labels small; messages body 13–14px, code 12px mono.
- `design.md` rules: modern-minimal, "function carries the page"; primary CTA `bg-ink text-paper`, secondary `border border-line bg-paper hover:bg-paper-sunken`, destructive `border-error/30 bg-error/10 text-error`; never `text-white` on `bg-ink`; silent success (no toasts), spinners not skeletons, disabled opacity 40.

### Radii / elevation

- Main pane `rounded-[14px]`; modals/cards `rounded-2xl` (16px); `rounded-xxl` 1.25rem; popovers/menus `rounded-xl` (12px); buttons/inputs `rounded-lg` (8px) (composer uses pill/rounded-2xl variants); sidebar rows `rounded-md` (6px); avatars/badges full.
- **Nested radius rule**: inner radius = outer radius − gap between them.
- Shadows: `.shadow-float` (main pane/overlays: ring 1px shadow/0.05 + 3 layered blur shadows, 10-26% of `--shadow`), `--shadow-lift` (four-layer soft elevation, used by `.shadow-lift` / update toast/composer), `shadow-pop` (menus), `shadow-chat`, `.hairline-ring` (0.5px overlay + 1px shadow), `.hairline-ring-strong`, `.hairline` border, `.focus-ring` (0 0 0 1.5px accent/0.45) on chatbox, `.ring-focus:focus-visible` (0 0 0 2px paper, 0 0 0 4px accent).

### Motion

- House curves: **ease-smooth** = `cubic-bezier(0.22, 1, 0.36, 1)` for reveals, layout, panels, glides; **ease-snap** = `cubic-bezier(.32, .72, 0, 1)` for menus, popovers, sheets. Never `linear` for UI movement (except shimmer/loop), never `ease-in` for appearing, never `transition-all`.
- `.press`: transform 120ms ease + bg/color/border/box-shadow/opacity 140ms ease; active `scale(0.97)`. Hover color 140ms ease. Sidebar width/pane left `200ms ease-out`. Landing fade 300ms/340ms. Menus `menu-in` 260ms snap (opacity + scale .97 + blur 5px→0). `fade-in` 180ms ease-out; `fold-in` 300ms smooth; `bubble-in` 240ms smooth; typing 1.2s infinite; `ring-in` 380ms smooth; shimmer 2.2s linear infinite; logo-spin 60s linear; setting-flash 1.6s; crew-stage 260/700/380ms; `.morph-height` 380ms smooth; selection `ink/0.18` light, `ink/0.28` dark. Respect `prefers-reduced-motion`.

### Layout dimensions

- Main window 1180×760, min 860×560. Pane inset 5px on top/right/bottom; left 253px when sidebar open (248px sidebar + 5px seam) else 5px. Sidebar `<aside>` `w-[248px]` (collapsed `w-0`, inner fixed 248px; project track `w-[496px]`). Pane drag band height 38px (macOS +86px left indent when sidebar collapsed; Windows caption buttons inset top-right). Window-level search/sidebar buttons: non-mac top 14px, left 182px (sidebar open) / 12px (closed); macOS left `calc(80px / zoom)` top `calc(32px / zoom − 14px)`; server-pill `h-7`; traffic lights center 32pt from top (`trafficLightPosition {x:20,y:30}`).
- Collection pages (`Page.tsx` `PageShell`): max-width 960px, padding `px-6 pt-8 pb-16`, page title 22px + subtitle 13px + right-aligned header actions + optional toolbar; section gap `mb-8`; cards `p-4`, `gap-3/4`, `rounded-2xl border border-line bg-paper-raised`; grids 1/2/3 cols (`sm:grid-cols-2/3`, Cards 3 at `lg`); list rows `ListGroup` + `ListRow` (expand in place, hover actions right, trailing switch/menu), `IconTile`, `Badge`, `Segmented`, `SearchField`, `Switch`, `Dialog`, `EmptyState` (dashed box, sentence, button matching header action), `OverflowMenu`, `useConfirm()`.
- Scrollbars 10px, transparent track, thumb `line-strong` only on hover (Windows persistent 55% alpha), sidebar list `.scrollbar-none`.
- Other secondary sizes: overlay 136×124; pilot 584×80; pointer 180×80; share 520×560.

---

## 6. Dependency Reality Check for GPUI

`app/package.json` runtime deps of interest and where they are actually used:

| Library | Actual usage (files) | Essential? | GPUI port note |
| --- | --- | --- | --- |
| `react-markdown` + `remark-gfm` + `remark-math` + `rehype-katex` + `katex` | `Message.tsx` (reply markdown), `sidepanel/Panel.tsx`; katex CSS imported in `index.css` | **Very high** (chat text) | No drop-in GPUI markdown. Use `pulldown-cmark` / `markdown` crate to parse to blocks; lay out with `gpui` styled text (`StyledText`/`TextView` with inline runs) or custom block renderer. Start with headings, paragraphs, bold/italic/code/links, lists, blockquotes, GFM tables, fenced code blocks. **Defer** math (KaTeX): render TeX source in a code style or plain fallback. Tables & nested lists are the hard part. |
| `react-syntax-highlighter` (Prism, `oneLight`/`oneDark`) | `Message.tsx` code blocks | High | `syntect` (or `tree-sitter-highlight`) to spans + custom painting; copy button, language label, line wrapping/scroll. |
| `Visuals.tsx` fenced ```chart / ```mermaid / ```ui, `UiBlock.tsx`, `finance/ChartBlock.tsx` | `Message.tsx` | Medium | Defer mermaid/ui/chart-in-reply; render as plain code block initially. `ui` blocks need a mini declarative UI (lines drawn progressively). |
| `mermaid` | Dynamically imported only in `Visuals.tsx:176` (diagram render); `mermaid` source → SVG injected in DOM | Low/Deferrable | No practical Rust port; keep as "show source" fallback. |
| `recharts` | Charts: `charts/GaugeArc.tsx`, `charts/TrendChart.tsx`, `charts/BarList.tsx`, `charts/mono.tsx`, `finance/ChartBlock.tsx`, `finance/StockView.tsx`, `today/GenUI.tsx`, `today/Tiles.tsx`, `admin/shared.tsx` | Low/Medium (Today/Analytics/Finance only, not core chat) | Draw simple bar/line/gauge with GPUI `canvas`/paths, or defer Today/Finance/Analytics. Not on P0 path. |
| `three` + `@react-three/fiber` + `@react-three/postprocessing` | `three` only in `LogoParticles.tsx` which is **imported nowhere** (dead); `@react-three/*` unused | **None** | Drop. Replace Landing decoration (CSS `LightRays`) with gradient/shader or static. |
| `framer-motion` | `Sidebar.tsx` (two-pane glide, row highlight), `TodoPanel.tsx` (fold), `today/Dashboard.tsx` (drag), `LoginScreen.tsx`, `Onboarding.tsx` (morph/transitions), `charts/mono.tsx` | Low (polish) | Use GPUI `Animation`/`with_animation` for sidebar slide/hover glides; drop the rest. |
| `lucide-react` | ~100 components, dozens of icons each | High (all chrome) | Ship lucide SVGs as assets and use `gpui::svg()` (or rasterize with `resvg`); map used icons to a small const enum. |
| `lightweight-charts` | Only `finance/CandleChart.tsx` | None for P0/P1 | Defer with Finance; custom candle drawing in GPUI `canvas` if ever. |
| `zustand` | `lib/store.ts`; `finance/financeStore.ts`; `finance/StockView.tsx` | Architectural | Recreate as a single GPUI `AppState` entity/global model (`Entity<AppState>` / `Global`), with async tasks (`cx.spawn`) updating state; no direct crate needed. |
| `thinking-orbs` | `Message.tsx` streaming indicator | Cosmetic | Replace with an animated shimmer text or 3-dot pulse (`.shimmer-text`, typing dots). |
| `posthog-js` / `@posthog/react` | `main.tsx`, `lib/posthog.ts`, `App.tsx` | None | Drop or defer analytics; keep local `POST /api/telemetry/event` optional. |
| `@tauri-apps/api` (`invoke`, `@tauri-apps/plugin-*`) | `lib/api.ts`, `cloud.ts`, `store.ts`, `update.ts`, `notify.ts`, `windowSync.ts`, `companionWindow.ts` | Native replacement | Replace with Rust: sidecar spawn/token (already Rust), HTTP client (`reqwest`), SSE parsing, browser open, notifications, global shortcuts, single-instance/deep-link, tray, autostart, dialog. |
| UI primitives (`Page.tsx`, `IconButton`, `Tooltip`, `Glide`, `Lightbox`, `ImageCard`, `ChatGptPlan`, `MonthUsage`, etc.) | many | Rebuild in GPUI | `ui` components to recreate: Button, Switch, Segmented, SearchField, Badge, ListRow, Card, EmptyState, Dialog + confirm, OverflowMenu, Tooltip, IconButton, Toast/banner. |

Other things needing Rust crates / native work: SSE streaming client (reqwest `bytes_stream` + line/frame parser — same as `streamChat`), `AbortController` → tokio task cancellation + `POST /stop`, file uploads (path/base64 to `/api/uploads`), attachments via native file dialog/drag-drop, localStorage equivalents (preferences file in `~/.zwork` or sidecar), image loading (`gpui::img` from file paths/data URLs), HTML widget iframes (Today) — would need a webview or defer, meeting audio capture + tray, dictation via Tauri commands (to be replaced natively), clipboard/copy, zoom (native scale factor / `rem` sizing), window drag regions (GPUI `window.start_window_move()` on mouse-down in drag areas), traffic-light insets (macOS), custom caption buttons (Windows/Linux).

Key simplifications for first GPUI milestone: chat markdown without math/mermaid/ui/chart; plain thinking text; tool cards as expandable rows; no wallpapers/dither/translucency/zoom/animations beyond fades; single light/dark Parchment palette (schemes later).

---

## 7. Prioritized Feature List

### P0 — Usable native app (launch → sign in → configure → chat with tools)
1. **App shell & launch**: main window 1180×760 (min 860×560), custom title bar drag regions, window controls, sidebar collapse (248px), base layer + floating pane, offline banner, boot progress gate, single-instance, tray (Show/Quit; Record later), global shortcut registration (optional).
2. **Backend lifecycle**: spawn/monitor `zwork-backend` (sidecar binary or same-workspace process), per-run `ZWORK_SIDECAR_TOKEN`, health polling `/api/health`, `ensure_backend`/`restart_backend` equivalents, log capture, respawn policy, stale-port cleanup, shutdown save (`/api/live-replies/save`) & kill.
3. **Cloud auth**: LoginScreen (Google via browser OAuth + localhost callback + exchange, email/password sign-in/up), token storage, `/api/session` check, logout, cloud user sync, sync cloud token to sidecar `zwork_router` key, hosted models upsert, Onboarding (can be minimal: pick name/job/look or skip → `/api/onboard/complete`), cloud unreachable error state.
4. **First-run/settings essentials**: Settings page with sections Account/Profile, General (start view, open-at-login, zoom), Appearance (light/dark/system + Parchment tokens), Models (provider list `/api/providers`, API key entry/`PUT /api/settings`, custom models CRUD, default model, ChatGPT-plan sign-in, backup models), Usage basics (monthly spend), Privacy toggles (`telemetry_enabled`, `error_reports_enabled`, `privacy_mask`, `learn_from_runs`), Help/about (version, logs, update check). Model selection in composer via `ModelPicker` (model + effort).
5. **Sidebar & chat list**: New chat, Home placeholder or Today stub, chat history buckets (Today/This week/Earlier), open chat (`GET /api/chats/:id`), rename (PATCH), delete, search modal (`Cmd+K`) minimal, account menu.
6. **Chat view + streaming**: optimistic send, `POST /api/chat/stream` SSE parser with all core events (`chat`, `status`, `delta`, `thinking_delta/thinking_end`, `tool_use`, `tool_result`, `activity`, `tool_start/progress/complete`, `meta`, `usage`, `error`, `done/end`, `heartbeat`, `message_ids`, `needs_setup`, `spend_warning/limit`, `backup_model`, `connection_lost`, `ask_question`, `permission`, `card`, `permission_recovery`, `todo_update`, `queue`, `queued`, `user_message`, `compaction`), re-attach via `GET /api/chats/:id/run/live?after=`, retry/restart logic, stop (`POST /stop`, AbortController equivalent), retry last message, regenerate (rewind/truncate), 5-min silence watchdog, `resume` after reload.
7. **Message rendering (basic markdown)**: user/assistant bubbles, headings, paragraphs, bold/italic, inline code, links, fenced code blocks with highlighting + copy, lists, basic tables, thinking section (collapsible), tool call cards (label/icon/spinner/result expand), error/permission/question states, ActionCards (minimal: open settings / connect), todo panel above composer.
8. **Composer**: textarea (auto-grow), Enter/Shift+Enter, Send/Stop, attach files/images via dialog/paste/detach (`POST /api/uploads`), slash templates optional, web-search toggle, security preset picker, plan mode, model picker, effort, editing/queue can follow.
9. **Permissions & questions**: approval card (Allow/Deny → `/gate/:gateId/approve|reject`), question card (`/answer-question`), or QuestionModal.
10. **Keyboard shortcuts & update check**: Cmd+N/K/`\`/`,`/L etc., updater card/toast (GitHub releases fallback is simplest; or link to releases).

### P1 — Core daily value
1. **Today (Home)** page: `/api/today` tiles (meetings left, jobs today, inbox unread, Ask box), meetings/waiting/overnight/inbox/schedules/tasks sections, layout persistence; Bento drag/resize and GenUI/widgets can be simplified or deferred.
2. **Inbox**: list, unread badge polling, filters, expand, read/all-read, done/undo, delete, approve ("Needs your OK").
3. **Scheduled tasks**: list with human summaries, quick-create from natural language, ScheduleModal (interval or daily weekdays/time, crew, only-when-changed, enabled), run now, delete, autostart toggle, week view optional.
4. **Notes**: list/search, create/edit markdown (plain text editor + preview), delete.
5. **Projects**: All projects grid (search, starred, cards), project page (chats, instructions/context GET/PUT, memory, timeline, files list/upload/delete), new project dialog with folder picker, move chat to project, sidebar project pane, project-scoped new chat.
6. **Artifacts (inline)**: file chips for outputs (`/api/files/stat`, `/api/files/open`), images/lightbox, chart blocks (basic GPUI drawing or code fallback), action cards.
7. **Onboarding polish & wallpapers/color schemes**: all theme presets, custom scheme, wallpaper/glow/translucency if time.
8. **Groups/Crew (basic)**: crew list/CRUD, picking a crew member or group for a chat, group polling `/api/chats/:id?from=`, shared rooms (share/join links, deep links `zwork://`), member sheet.
9. **Resume/reliability extras**: chat export (JSON/Markdown), branches/versions if cheap, concurrent-work banner, share-window picker (if desktop control exists).
10. **Native integrations**: notifications (`notify`), open external URLs/files, folder chooser, save file, zoom, launch-at-login, tray meeting item placeholder.

### P2 — Breadth / power features
1. **Connectors**: Composio catalog/search/accounts/connect/disconnect, MCP servers add/remove/enable/connect/discover/import, tool list.
2. **Skills**: installed list, store shelf/browse/search/detail/install/remove/packs.
3. **Pilot / Quick control**: `pilot` + `pointer` windows, global shortcut `Cmd/Ctrl+Shift+Space`, `/api/pilot/run|stop|answer` streaming, `/api/desktop/*` screen capture.
4. **Finance**: full workbench (Markets/Stock/Screener/Portfolio/Compare/Calendar) with candle chart, portfolio/practice/alerts/watchlist, embedded finance chat.
5. **Meetings & dictation**: recording windows/tray recorder, `/api/meetings/*` audio streaming + Whisper model download, meeting notes; dictation mic in composer.
6. **Updater in-app install** (Tauri-updater equivalent), full telemetry/PostHog, error reports, log upload.
7. **Analytics & Plan**: cloud usage gauges/heatmap, pricing, Stripe checkout/portal, access-code redeem, team notice, billing return page.
8. **Companion overlay** (currently disabled upstream), Chrome extension bridge management in Settings, Admin (web only, skip), Mail (hidden, skip).
