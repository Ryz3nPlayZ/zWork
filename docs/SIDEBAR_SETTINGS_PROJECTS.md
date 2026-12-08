# Sidebar, Settings and Projects: proposal

Status: **proposal, waiting for the owner's OK** (Phase A). Nothing here is built yet.
Mockups: `docs/wireframes/sidebar-settings-projects.html` (open it in a browser; the project slide is clickable).

The three share one space: the sidebar decides what is one click away, Settings takes what moves out of it, and Projects change what the sidebar shows. So they are designed together.

Audience reminder: students and professionals doing recurring office paperwork, $12/month. Words in the UI are plain ("folder", "chats", "files"), never "workspace", "context", "cwd".

---

## 1. Sidebar

### What is there now (`app/src/components/Sidebar.tsx`)

| Row | Where | Verdict |
|---|---|---|
| Logo / Home | header | keep |
| New chat ⌘N | nav | keep |
| Scheduled | nav | keep: recurring paperwork is the product wedge |
| Inbox (unread badge) | nav | keep: where finished runs land |
| Crew | nav | keep |
| Finance | nav | **optional** (a vertical, not everyone's) |
| Projects | nav | keep, and projects get rows of their own (see §3) |
| Connectors | nav | **move**: set up once, rarely visited |
| Skills | nav | **move**: same; used through the composer's `/` menu |
| Chat history (Today / This week / Earlier) | body | keep, but it **hides every project chat** today (filtered out by `project_id`) |
| More → Analytics, Plan | footer | **move** into Settings |
| Settings ⌘, | footer | becomes part of an account row |
| Search, sidebar toggle | window-level (App.tsx) | keep where they are |

That is 8 nav rows plus a 2-level footer before the first chat. The chats, which people come back for, start a third of the way down.

### Proposal

```
┌──────────────────────────┐
│ ◐ zWork                   │
│                           │
│ ✎ New chat           ⌘N  │
│ ✉ Inbox                3  │
│ ◷ Scheduled               │
│ ☺ Crew                    │
│                           │
│ Projects               +  │   ← section, not a page link
│ ▸ Taxes 2026              │   ← up to 5, starred first then recent
│ ▸ Thesis                  │
│ ▸ Rental flat             │
│   All projects            │
│                           │
│ Today                     │
│   Q3 receipts  ▫Taxes     │   ← project chats show, with a tag
│   Email to landlord       │
│ This week                 │
│   …                       │
├──────────────────────────┤
│ (JD) Jamie Doe   62% left │   ← account row → menu
└──────────────────────────┘
```

- **Nav: 4 rows** (New chat, Inbox, Scheduled, Crew). Finance shows only if the user turns it on (Settings › General › Sidebar, or right-click the sidebar › Show Finance). People who have used Finance get it on by default on upgrade.
- **Projects become a section** with their own rows, like ChatGPT. Clicking one opens the project (§3).
- **Connectors and Skills move to Settings** (Claude puts both there). They stay reachable where they are used: the composer's `+` menu links "Connect an app…", and `/` lists skills. *Owner decision 1.*
- **The footer becomes one account row**: avatar, name, and how much of this month's allowance is left. Clicking opens a menu: Settings ⌘, · Usage & plan · Keyboard shortcuts · Help & feedback · Sign out. This is the ChatGPT/Claude pattern, so it is already familiar, and the allowance stays visible without a page.
- **Project chats appear in the main list** with a small project tag. Today they vanish from the sidebar entirely, which is the same "hidden chats" problem the owner worries about for the project sidebar. *Owner decision 3.*

---

## 2. Settings

### What is on this branch now (commits baea54e, 927d8ca)

Profile · Account · General (default model, templates, desktop companion, help & about) · Appearance · Computer access · Privacy · Memory · Models (+ AI apps).

### What ChatGPT, Claude, Gemini and Perplexity have that zWork lacks

Rated by how much it matters to a non-technical user. "Code" = what zWork already has under the hood.

| Setting | ChatGPT | Claude | Gemini | Perplexity | zWork now | Matters | Proposal |
|---|---|---|---|---|---|---|---|
| Usage & plan in Settings | ✓ | ✓ | ✓ | ✓ | separate pages behind *More* | high | **Usage & plan** section (Analytics + Plan merged) |
| Notifications (task done / needs you) | ✓ | ✓ | ✓ | ✓ | none in Settings | high: agent runs are long | **Notifications** section |
| Launch at login | ✓ (Mac) | ✓ | – | ✓ | **code exists** (`set_launch_at_login`), no UI | high | General › Start up |
| Quick-launch hotkey | ✓ ⌥Space | ✓ quick entry | ~ | ✓ | companion shortcut, behind a flag | medium | General › Start up (when companion ships) |
| Keyboard shortcuts list | ✓ | ✓ | ~ | ~ | modal exists, not in Settings | medium | **Keyboard shortcuts** section |
| Default model + effort | ✓ | ✓ | ✓ | ✓ | default model only, in General | medium | move to **Models**, add effort |
| Data export | ✓ | ✓ | ✓ | ~ | missing | medium | Data controls › Export all chats (zip of Markdown + files) |
| Delete all chats | ✓ | ✓ | ✓ | ✓ | missing (only "clear saved copy") | medium | Data controls › Delete all chats |
| Chat history retention / auto-delete | temp chats | incognito | ✓ 3/18/36 mo | ✓ | missing | low–medium | Data controls › Keep chats for: Forever / 1 year / 90 days (later) |
| Training opt-out | ✓ | ✓ | ✓ | ✓ | n/a: zWork never trains; stats toggle exists | high (trust) | keep the plain statement, rename toggle "Help improve zWork" |
| Language | ✓ | ✓ | ✓ | ✓ | missing | medium | General › Reply language now; app language later (needs i18n) |
| Voice | ✓ voices | ✓ | ✓ | ✓ | dictation exists; glow is in Appearance | medium | **Voice** section: dictation key, mic, spoken language, glow |
| Connected apps | ✓ Apps | ✓ Connectors | ✓ Apps | ✓ | sidebar page | high | **Connected apps** section (decision 1) |
| Browser extension | Atlas | ✓ Claude in Chrome | – | Comet | in Computer access | medium | stays where it is (Permissions session owns that section) |
| Updates | auto | auto | auto | auto | updater exists; only version shown | medium | About › Check for updates, Install automatically |
| About & help | ✓ | ✓ | ✓ | ✓ | inside General | medium | own **Help & about** section |
| Archived chats | ✓ | – | – | – | missing | low | skip for now |

Sources: ChatGPT settings docs (learn.chatgpt.com/docs/app/settings), Claude quick entry help (support.claude.com/en/articles/12626668), ChatGPT Projects help (help.openai.com/articles/10169521). Ticks without a link are from product knowledge as of mid-2026; spot-check before quoting them anywhere public.

### Proposed structure

Grouped nav, headings in faint 11px text (same as the sidebar's bucket labels). Search stays on top.

```
You                 Profile · Account · Usage & plan
App                 General · Appearance · Notifications · Keyboard shortcuts · Voice
AI                  Models · Memory
What zWork can use  Computer access · Connected apps · Skills
Data                Privacy & data
                    Help & about
```

| Section | Contents |
|---|---|
| Profile | as built (name, what you do, about you, reply style) |
| Account | as built; plus Delete account at the bottom |
| **Usage & plan** | allowance bar, resets on, current plan + Change plan, usage chart (from AnalyticsPage), invoices. Replaces the Analytics and Plan pages |
| General | Start up (launch at login, open in background, quick-launch hotkey), Reply language, Templates, Sidebar (show Finance) |
| Appearance | as built, minus Voice glow |
| **Notifications** | When a task finishes · When zWork needs your OK · Scheduled task results · Sound. Each is a switch; one "Test" button |
| **Keyboard shortcuts** | the KeybindingsModal list, inline and searchable, with rebinding where it exists |
| **Voice** | dictation shortcut, microphone, spoken language, voice glow |
| Models | default model + default effort at the top, then the model list, then AI apps. The **Subscription sign-in** session adds "Use your ChatGPT/Claude subscription" here |
| Memory | **placeholder** for the Memory research session: the current saved-memories editor stays; a slot for "Memory in projects" (see §3) |
| Computer access | **untouched** (Permissions session) |
| **Connected apps** | today's Connectors page, moved |
| **Skills** | today's Skills page, moved |
| Privacy & data | stats toggle, "your content is never collected", clear saved copy, Export all chats, Delete all chats, (later) retention, policies |
| **Help & about** | version + engine, Check for updates, Install updates automatically, What's new, Logs, Redo onboarding, Contact support |

The Settings header gets a back arrow that returns to wherever you came from (today it always goes to chat).

Side note from the screenshot that came with the brief: the model picker shows raw endpoint URLs ("Z.AI Coding Plan · https://api.z.ai/…") and two rows both called "GLM-5.4". The URL belongs in Settings › Models, not the picker; the picker subtitle should be the source only ("Z.AI", "Your Claude sign-in"). Not part of this work unless the owner wants it folded in.

---

## 3. Projects

### What a project is today

`~/.zwork/projects/<id>/` with `project.json`, `context.md` (instructions), `project_memory.md`, and `files/` (uploads). A chat belongs to a project only if it was started inside it (`project_id` on the chat), and can never move in or out. The agent gets the instructions, the memory notes and a list of uploaded files in its prompt. Its working folder is still the app's own (`std::env::current_dir()`), and files it makes go to `~/.zwork/workspace/outputs`. `chat_ids` in `project.json` is written once as `[]` and never updated.

### How others do it

| | Scope | Where project chats show | Move chats | Files | The cost |
|---|---|---|---|---|---|
| **Claude Projects** | knowledge + instructions | inside the project page *and* in global Recents | menu | uploaded knowledge | the sidebar never changes, so a project doesn't feel like a place |
| **ChatGPT Projects** | files + instructions + optional project-only memory | nested under the project row; not in main history | drag onto project, or menu | uploads | project chats disappear from history |
| **Cursor workspaces** | one folder = one window | only in that window | no | the whole folder | total isolation; switching = another window |
| **Arc spaces** | own pinned tabs, colour, profile | only in that space | drag | – | you can lose things in another space; saved by a persistent switcher row and a spatial left/right model |

What to take: Arc's spatial slide and always-visible way back; ChatGPT's drag-to-move and per-project memory switch; Cursor's "the project *is* a folder"; Claude's "project chats still show in Recents".

### The design: a project is a place you slide into, with the door left open

**One invariant: the sidebar always contains the chat you have open.**

- The **home sidebar** contains every chat (project chats included, tagged). It never moves on its own.
- Clicking a project row, the project tag on a chat, or the breadcrumb in a chat's header **slides the sidebar left** into the **project sidebar**.
- The project sidebar contains only that project's chats, so if you open something outside it (from Search, Inbox, a notification, "Recent elsewhere"), it **slides back** by itself. You can never be looking at a chat the sidebar doesn't show.

```
 Home sidebar                     Project sidebar (slid in from the right)
┌──────────────────────────┐     ┌──────────────────────────┐
│ ✎ New chat           ⌘N  │     │ ‹ All chats          ⌘[  │  ← always first row
│ ✉ Inbox                3  │     │                          │
│ ◷ Scheduled               │     │ ▣ Taxes 2026        ⋯    │
│ ☺ Crew                    │     │   ~/Documents/Taxes 2026 │  ← the folder, click = open
│                           │     │                          │
│ Projects               +  │ ──▶ │ ✎ New chat in Taxes      │
│ ▸ Taxes 2026  ◀ click     │     │   Instructions           │
│ ▸ Thesis                  │     │   Files in the folder  12│
│                           │     │                          │
│ Today                     │     │ Chats                    │
│   Q3 receipts  ▫Taxes     │     │   Q3 receipts            │
│   Email to landlord       │     │   1099 from bank         │
│                           │     │   Estimated payments     │
│                           │     │                          │
│                           │     │ Recent elsewhere         │  ← the door left open
│                           │     │   Email to landlord      │
│                           │     │   Thesis outline  ▫Thesis│
├──────────────────────────┤     ├──────────────────────────┤
│ (JD) Jamie Doe  62% left │     │ (JD) Jamie Doe  62% left │
└──────────────────────────┘     └──────────────────────────┘
```

How it answers the tension:

1. **Nothing outside the project is hidden for long**: "All chats" is always the first row (and ⌘[ or a two-finger swipe right), and "Recent elsewhere" keeps your 3 latest other chats in reach. Opening one of them slides you home and opens it.
2. **The home list still has everything**, so the project sidebar is a focus view, never the only way to reach a chat.
3. **The slide is spatial**: projects are "to the right" of home, so back is always left. Same path in and out.
4. **Collapsed sidebar**: the chat header shows a breadcrumb `Taxes 2026 › Q3 receipts`, so you still know where you are.

The alternative, if the owner prefers no scoped view at all: ChatGPT-style inline expand (the project row opens downward to list its chats, nothing slides). Cheaper, no hiding, but a project never feels like its own place and long projects push Recents off screen. *Owner decision 2.*

### Motion

- One 496px track holding both panes; `translateX` 0 ↔ −248px. framer-motion is already a dependency.
- Click-triggered: spring, damping 1.0, response ~0.35s (no overshoot: nothing was thrown).
- Two-finger horizontal swipe on the sidebar tracks 1:1 (wheel `deltaX`, grab offset kept), rubber-bands past the ends, and on release projects momentum (`v/1000 · 0.998/0.002`) to choose home or project, handing off the release velocity to the spring.
- Interruptible: a second click or swipe mid-flight starts from the on-screen position.
- `prefers-reduced-motion`: a 150ms crossfade, no slide.
- Focus moves to the new pane's first row; an `aria-live` note says "Taxes 2026" / "All chats". The hidden pane is `inert`.

### Getting chats into and out of a project

| Way | In | Out |
|---|---|---|
| Start inside | "New chat in Taxes", or ⌘N while in the project sidebar | – |
| Start from home | the landing composer shows a project chip ("No project ▾"); pick one before sending | remove the chip |
| Row menu | ⋯ › Move to project › (list, + New project…) | ⋯ › Remove from Taxes 2026 |
| Drag | drag a chat onto a project row | drag a project chat onto "‹ All chats" |
| Delete the project | – | dialog: "Keep the 6 chats (they move out)" (default) or "Delete them too". The folder on disk is never touched |

A moved chat keeps its messages; its next reply uses the new project's folder and instructions. A one-line note goes in the chat: "Moved to Taxes 2026".

### What the folder means

The owner's idea, made concrete. On **New project** you name it and pick its folder:

```
┌ New project ─────────────────────────────────┐
│ Name         [ Taxes 2026                   ] │
│ Folder       (•) New folder: Documents/zWork/ │
│                  Taxes 2026                   │
│              ( ) Use a folder I already have… │
│ What's it for? (optional)                    │
│              [                              ] │
│                         [Cancel] [Create]     │
└──────────────────────────────────────────────┘
```

The default needs no understanding of folders; picking an existing one is one Finder dialog. Then, for every chat in the project:

1. **It is the agent's working folder.** Relative paths start there; "the receipts" means the receipts in that folder.
2. **Files zWork makes are saved there**, so they show up in Finder next to the user's own files (not in the hidden outputs folder). *Owner decision 4* (root of the folder vs a `zWork` subfolder).
3. **Files as context, read on demand.** Each turn the prompt lists what's in the folder (names, sizes, dates; recent first; capped at ~200 entries, subfolders summarised). Contents are read only when needed, with the existing read/extract tools. Nothing is uploaded or indexed.
4. **Inside the folder, reading and saving needs no prompt; deleting or overwriting the user's files still asks.** Outside it, today's Computer access rules apply unchanged.
5. **"Add files"** on the project copies files into the folder (today they go to `~/.zwork/projects/<id>/files`).
6. **Guards**: refuse the home folder itself, the whole Desktop/Documents root, system folders and the app's own data folder; warn when a folder holds more than ~5,000 files or is already another project's. If the folder is moved or deleted, the project shows "Can't find Taxes 2026" with **Locate…** and the agent falls back to the outputs folder.
7. **Existing projects** keep working: their folder is set to their current `files/` directory, and a quiet note offers "Choose a folder for this project".

### Instructions and memory

- **Instructions** stay per project, stored in app data (`context.md`), not in the user's folder: a hidden `.zwork` file in someone's Taxes folder would confuse them, and it would be read by other tools. Edited from the project sidebar's "Instructions" row and from the project page. If the folder has its own `AGENTS.md`/`CLAUDE.md`, the harness already loads those from the working folder; that keeps working.
- **Memory**: a placeholder until the Memory research session lands. The slot is one switch on the project page, "Use what zWork knows about you in this project" (on by default; off = ChatGPT's project-only memory), plus the existing "What zWork remembers" panel for this project.
- **Project page** (main pane when a project is open but no chat): name, description, folder, instructions, the folder's files, memory, and a composer "Start a chat in Taxes 2026". This is today's ProjectView detail, re-pointed at the folder.

### Stress test (questions a sceptic would ask)

| Question | Answer |
|---|---|
| I'm in project A's sidebar and open a project-B chat from Search. | Sidebar slides to B (invariant). From home, it would stay home. |
| ⌘N inside a project? | New chat in that project; the composer chip shows it, ✕ to start outside. |
| A scheduled task made in a project chat? | Runs with that project's folder and instructions; its results land in Inbox as today. |
| Sidebar collapsed? | Breadcrumb in the chat header; clicking the project name opens the sidebar in project view. |
| 30 projects? | Home shows 5 (starred, then recent) + "All projects" (searchable page). |
| Folder is iCloud/OneDrive with cloud-only files? | Listing works; reading a cloud-only file may download it first. Say so in the file row. Risk below. |
| Two projects on one folder? | Allowed with a warning; they share files, not chats or instructions. |
| Web app? | Unchanged: chat only, no projects. |
| Crew chat in a project? | Both apply: the crewmate's avatar shows, the project folder is the working folder. |

---

## 4. Decisions needed from the owner

1. **Connectors and Skills**: move into Settings (recommended), or keep as sidebar pages? And Finance: off unless turned on (recommended; on for people who've used it), or always shown?
2. **Project navigation**: slide into a project sidebar with "All chats" + "Recent elsewhere" (recommended), or ChatGPT-style inline expand with no scoped view?
3. **Project chats in the main list**: show them with a project tag (recommended), or keep hiding them as today?
4. **Project folder**: required at creation with "New folder in Documents/zWork" as the default (recommended), and files zWork makes saved in the folder's root (recommended) or in a `zWork` subfolder?
5. **Phase B scope for Settings**: build the moves plus the cheap gaps now (Usage & plan, Notifications, Keyboard shortcuts, Voice, launch at login, updates, Help & about) and leave Export / Delete all / retention / app language for a later PR (recommended), or all of it now?

## 5. Phase B plan (after the OK)

- Sidecar: `folder` on `project.json` (+ migration), `PATCH /api/chats/:id {project_id}` for move in/out, per-turn working folder = project folder, outputs into it, folder listing in the prompt, folder guards, project delete keeps chats by default. Fix the stale `chat_ids`.
- Sidebar: home/project panes on a framer-motion spring track, swipe, reduced motion, account row, project rows, project tags, drag to move.
- Settings: grouped nav, the new sections, Analytics/Plan pages folded into Usage & plan (old views redirect).
- ProjectView: create dialog with folder, project page re-pointed at the folder.
- Verify in the running app against a dev sidecar on **port 8788**, with screenshots; commit and push per step; PR against main noting it also carries the Settings rebuild from `site/redesign`.
