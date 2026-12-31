# Changelog

All notable changes to zWork are documented in this file.

## v0.8.8

### New
- **Quick control.** Press Cmd+Shift+Space on a Mac, or Ctrl+Shift+Space on Windows and Linux, to open a small bar over any app. Ask where something is and zWork puts a ring around it. Or ask it to do the task: it works in the app in front, and stops for your OK before a risky step such as Send, Delete or Pay.
- **Meetings know your calendar.** A recording made during a calendar meeting is tied to it, so its notes know the meeting's name and who was invited. Start one with the Record button on Home, or from the zWork icon in your menu bar or tray.
- **Fix meeting notes.** Edit a meeting's title and notes after zWork writes them.
- **Report a reply.** If a reply is harmful or wrong, press the thumbs-down under it to tell the zWork team. Only that reply and your note are sent.
- **Report a problem.** In Settings, Help you can now write what went wrong. You can also do it from the sign-in screen, or when zWork stops working. Your note goes to the zWork team with the error logs, and your messages, files and keys are left out. The guides are one click away there too.
- **Search finds more.** Quick search (Cmd+K, or Ctrl+K) now also looks at what was said in your chats, takes words in any order, and goes to every page. It no longer misses the first letters you type.
- **Words as you speak.** Dictation with the speech model on your computer now shows your words while you talk.
- **Places, products and people as cards.** Ask for hotels or a gift and you get pictures, prices and links side by side instead of a table.
- **Routine emails without asking each time.** When a scheduled job wants to send an email, you can choose "Approve and don't ask again" for that same job. The job's page shows what it does without asking, and you can take it back there.
- **Your OpenCode in zWork.** If you use OpenCode on this computer, it can answer your chats. zWork starts it and never sees its login.
- **For your paperwork.** Three new skills: plan first, questionnaire and handover note.
- **Market watch.** A ready-made weekly job that tells you what people said online about you and your competitors.

### Fixes
- **One message, one reply.** When your connection drops as you send, zWork no longer sends the message twice.
- **Asks before your files are deleted.** With "Ask before changes" on, zWork now also asks when a step deletes, moves or saves over your files with a loop or a small script, and with Windows commands. The question names the file and the folder, and a yes covers that one step only.
- **Opens without internet.** zWork opens with your chats when you're offline or our servers have trouble. It used to ask you to sign in again.
- **Signing in.** If you close Google's page, you can try again at once.
- **Small screens.** On a small laptop, the message box is no longer hidden behind the taskbar.
- **Quicker on slow computers.** zWork starts faster and no longer freezes for a second while it does. Long chats open quickly too.
- **Recordings go to the right meeting.** When one meeting follows another, a recording stays with the one whose Record button you pressed. It could end up under the next one.
- **Every chat keeps its model.** A chat goes on with the model you last used in it, also after a restart.
- **A declined card.** zWork tells you when a payment didn't go through, so you can fix it before your plan ends.
- **Your message stays.** If zWork can't take a message while it's working, the message stays in the box.
- **Privacy, in plain words.** Settings now says exactly what happens to your messages, on your computer and on our servers.
- **Claude Code's key.** On a new install, zWork uses it only if you turn that on.
- **Linux.** zWork starts again on Ubuntu 24.04 and similar systems. If yours only ever says "Running Offline", run the install command once more.
- **Apps that are still opening.** When zWork works in another app, it gives a new window a moment before it decides it can't use it.
- **Replies that stop halfway.** When a reply goes quiet, zWork asks for it again instead of waiting forever.
- **A reply that isn't done no longer looks done.** While zWork works on, it keeps saying so, and a message you send in the meantime shows once.
- **Group chats.** Someone you removed can come back with a new invite link.
- **Safety checks.** Your choice in Settings stays after a restart.
- **Older projects.** Deleting one keeps the files in its folder.
- **Pictures on Windows.** Showing a new picture no longer freezes zWork.
- **Web pages.** zWork can read very complicated pages it used to fail on.

## v0.8.1

### New
- **Jobs that start from an email.** A scheduled task can now start when a matching email arrives in your connected Gmail, not only at a set time. It works while zWork is open, and on its own it only reads and reports; anything else waits for your OK.
- **Error reports.** When something breaks, zWork can send a short report so it gets fixed. Reports carry the kind of error, a short cleaned-up error message, your app version and system, never your chats, files or what tools returned. Turn them off in Settings, under Privacy.

### Fixes
- **Stop means stop.** Pressing Stop also stops any helper agents the assistant started.
- **Scheduled tasks.** Tasks no longer get stuck showing as running, and a run you stopped no longer shows as finished.
- **Plain error messages.** When a model provider fails, you see a sentence about what went wrong instead of raw code.
- **Pages open instantly.** Finance, Connectors and the other pages no longer pause before they appear.
- **Mail.** zWork stops offering Gmail in builds where it can't connect it.
- **Mac title bar.** Search and the sidebar buttons line up with the window buttons at any zoom.
- **Faster replies.** Each chat starts the same way every time, so providers can reuse their cache and answer sooner.

## v0.8.0

### New
- **Home.** zWork now opens on Home. It shows today's meetings, each with the latest mail from the people in it and your notes from last time. It also shows up to five emails waiting on your reply, each with a drafted answer you can edit and send, and nothing goes out until you press Send. Below that is what your scheduled tasks did overnight. If you'd rather start on a new chat, change it in the page's preferences.
- **Widgets you make by asking.** Ask in chat for something to keep on Home, like "a world clock for Tokyo and Lisbon" or a reading list, and zWork builds it there. Each widget has a Change button. Widgets can't reach the internet. They can only save their own state and look up stock prices.
- **Mail on your computer.** Connect Gmail on the Mail page and zWork keeps a read-only copy of your last 90 days of mail on this computer, synced every five minutes. zWork finds and reads your mail from that copy instantly. Mail itself is a plain reader with search, folders and a reply box. Clear cached mail and Disconnect Gmail are in its menu.
- **Notes.** The Notes page keeps notes on this computer, one per meeting when you start them from Home. zWork can search, read and add to them, so what was said comes back the next time that person or topic does.
- **zWork in Chrome.** The Chrome extension opens zWork's chat in Chrome's side panel, next to the page you're on. Ask it to do something on the page and it reads the page, then clicks and types for you. To set it up, open Settings, then Computer access, then Connect Chrome. It shows a 6-digit code and the two steps to add the extension.
- **Projects live in a folder.** A project is now a folder on your computer with its own chats and instructions. Clicking a project opens its own sidebar, and Back returns you to all chats.
- **Buttons under replies.** When something only you can do, like connecting Gmail or adding a model key, zWork puts a Connect or Open Settings button under its reply instead of describing where to go.
- **Pictures by need.** Pictures that must show exact text or a precise layout go to a stronger image model on paid plans. Paid plans can also make short animated GIFs, and GIFs play in the chat.

### Improvements
- **Desktop control on Mac sets up in two steps.** It now runs in a helper called zWork Desktop Control, shipped inside zWork. Setup asks for two permissions in turn, "Control your apps" and "See your screen", and each permission gets one row in Privacy & Security.
- **A shorter sidebar and grouped Settings.** The sidebar shows Finance only if you use it. Settings, Usage & plan, Shortcuts, Help and Sign out sit behind one account row. Settings is grouped by topic and has a profile you fill in.
- **Finance is calmer.** Changing the chart range keeps the old chart until the new one arrives. The big price follows your pointer along the chart. Your watchlist and the biggest moves come before the heatmap. Gains and losses carry a sign or arrow, not just colour.
- **Menus match.** Every menu uses the same sliding highlight, and your own models have a side menu in the model picker.

### Fixes
- **Stop really stops.** A message sent after pressing Stop now starts a new reply. Before, it could sit in the queue forever.
- **No more "ran late" floods.** A long scheduled task no longer posts a "ran late" notice every minute while it's still running.
- **Exact pictures work.** They failed with a server error.
- **Long sessions stay light.** Finished replies no longer leave files open, and a model that keeps failing shows its error after a few tries instead of retrying for half a minute.
- **macOS asks for permissions less.** Checking whether permissions are granted no longer starts desktop control, which caused repeated prompts.
- **Mac window fixes.** Clicking zWork in the Dock brings back a window hidden at login. The red, yellow and green window buttons stay lined up with the header icons after full screen, a display change or a theme switch.
- **The composer.** A pasted image attaches once instead of twice. The model menu stays on screen. The "Drop files to attach" layer closes when you press Esc or drop somewhere else.
- **Offline banner.** It clears by itself when zWork's engine answers again, and it shows up within seconds when the engine is down. File links in replies open the file.
- **Dictation stops asking again.** Dictation no longer asks for the microphone each time you use it.

## v0.7.2

### New
- **The agent can search past chats.** "Like last time" and "what did we decide" now get looked up instead of guessed. A new search finds the earlier chats that mention it, with a few short quotes, and any one of them can be read in full.
- **Big results from connected apps are no longer cut off.** When a connected app returns more than fits, zWork saves the whole thing to a file and tells the agent how to read on from there, instead of throwing the rest away.

### Improvements
- **The agent can fix and forget.** A saved memory that's out of date can be replaced or removed when you ask, instead of piling up contradicting notes. Scheduled tasks can do the same with their own saved notes. If the piece the agent quotes matches more than one saved note, nothing changes and it asks for a longer quote.

### Fixes
- **A long email no longer breaks a connector reply.** Very long results were cut at a fixed point, which could land in the middle of a character and crash. The cut now falls between characters.
- **Connectors matches the rest of the app.** The Add a connector and Import dialogs use the same look as every other dialog, the three ways to add a server share one control, and the app detail pages line up with the shared title and spacing.

## v0.7.1

### New
- **Send logs when something goes wrong.** Settings has a "Problem with zWork?" box. Send logs uploads zWork's error logs after one confirm. It never includes your messages, replies, files or keys. You get a short code like ZW-4F7K9Q to pass on. Open log folder sits beside it.

### Improvements
- **A calmer usage note.** When your allowance is used up, the message box says when you can start new tasks again (for example "on Sunday at 12:13 PM"). It has See usage and, on plans with a bigger option, an Upgrade button, in neutral colours instead of an amber warning. Once that time comes, it checks again on its own. Near the limit it's one quiet line with a small meter.
- **Long runs use far fewer tokens.** Older screen reads and web pages are shortened before each step, so one big page no longer rides along on every later step. The saved chat keeps them in full.

### Fixes
- **Long chats no longer freeze the window.** Earlier replies aren't redrawn while a new one streams in, and a busy background process can no longer lock up the whole app. A slow chat no longer gets the others restarted with it.
- **Long answers keep their ending.** zWork saved the chat after every word, and on slower computers (Windows especially) it fell so far behind that the end of a long reply was lost. It now saves in batches.
- **Commands with lots of output stay smooth.** A long listing no longer floods the window line by line, and a command that opens a desktop app no longer hangs the chat.
- **Windows tidies up after itself.** Removing a connector or quitting zWork stops the programs it started. Saving chats no longer fails when antivirus briefly holds the file, and no console windows flash up.
- **Clicking items on screen works again** with the current CuaDriver.
- **macOS window buttons line up** with the search and sidebar icons again.

## v0.7.0

### New
- **Crew.** Make crew members — a name, a look, a colour and a short briefing — and pick one for a chat from Ask… in the composer, or assign one to a scheduled task. Their instructions join the turn, only their own connected apps reach the agent, and they answer as themselves, with their avatar on the chat, in the sidebar and in the Inbox. A Crew page adds, edits and removes them, and making one is a full-window stage where they stand in a light of their colour while you name and brief them. Avatars show what a member is doing: working while one of their chats runs, asleep while they wait on a scheduled task.
- **A finance desk.** An index strip, an S&P 500 heatmap by market value, the day's movers and calendar; candlestick charts with volume and indicators; a page per stock for overview, financials (annual and quarterly), earnings, filings, news and ownership; Compare for up to five tickers; a screener you describe in words and save; a portfolio entered by hand or imported from Fidelity, Schwab, Robinhood or Webull, with its sector mix and value next to the S&P 500; and a practice account with $100k of pretend money and market or limit orders. Price alerts and a weekday morning brief arrive in the Inbox, and the chat beside the desk sees the stock you have open, so "how did it do?" works. A `/` command bar, `j`/`k`, `1`–`7` and `w` shortcuts, and a compact density for terminals-at-heart.
- **A skills shelf.** A Skills page in the sidebar lists office skills from skills.sh with search and a page per skill showing what it tells zWork, its licence and any programs it runs — one step to add, one to remove. The skills that ship with zWork and the ones your other AI apps left on this computer are listed too.
- **Connectors is a storefront.** 129 apps from Composio's catalogue, the popular office ones first, grouped in plain words, with a page per app that says what zWork can do there, example requests and a one-click connect. The 52 most common apps (Gmail, Outlook, Teams, Drive, Slack, Jira, HubSpot and more) carry their own full-colour logo, bundled so they work offline.
- **Picture making.** Ask zWork for a picture and describe its shape (square, widescreen, a phone screen); it's made on your plan's allowance, saved to the outputs folder and shown under the reply in its own frame, with Open, Copy, Show in folder and Try again beneath it.
- **Dictation.** The mic beside Send listens; words appear in the message box as you speak, a glow along its bottom edge follows your voice, and Done, Esc or Enter stops without sending.
- **Diagrams in replies.** A reply can draw a mermaid diagram — flows, timelines, how things connect — rendered as a clean picture in your theme instead of code, alongside the self-contained pages it could already make.
- **Edit a sent message.** Choose Edit on any of your messages and it loads back into the composer; sending rewinds the chat — the old turn is parked as a Version and leaves the model's context — then runs fresh, so the answer follows what you meant, not what you mistyped.
- **The app icon follows your Mac.** A dark-mode icon that tracks light, dark and tinted appearance, with a setting to pin it to Light or Dark if you'd rather it stay put.

### Improvements
- **A much lighter appetite for tokens.** A connected app's actions stay off until zWork turns that app on for the task, so a plain message no longer ships every Gmail and Notion action to the model — about 14k tokens a step instead of about 87k — and the agent's own instructions are a third shorter.
- **Your allowance tells the truth.** When it's used up the chat says so within a second instead of thinking for minutes, and the chat box warns you at 80% and when it's gone, with a See usage link.
- **Live runs survive a reload.** Reload the app while a chat is working and it picks the live reply back up instead of showing it finished; send a message to a chat that's still working and it joins that run as a follow-up instead of starting a second one beside it.
- **Attachments read and show properly.** Attached PDFs and Office files open with the built-in document reader, files can be dropped anywhere on the window, and attachments appear as a thumbnail or a file card with its type and size. Pictures open full size, in the composer and in replies.
- **Web reading degrades gracefully.** Search falls back to DuckDuckGo when the primary allowance runs out, and pages that need JavaScript or block plain requests are read through a free reader service.
- **Setup and analytics are rebuilt.** Onboarding is one screen — pick a first job if you want one, pick a look, start — with a Redo onboarding button in Settings. Analytics is three calm panels: last week's messages against the week before, your plan's limits, and a year of days with the busiest one called out.
- **Scheduled tasks start from a box.** Describe the task in plain words, then Repeat, Days, Time and Crew — the name comes from the plan when you leave it blank, and Enter opens the editor.
- **One look everywhere.** Rows, menus, cards and the sidebar share a single sliding hover and one selected fill; saved themes show as preview tiles; a Chat text size slider sizes replies from 13 to 19 px; the dictation glow follows your theme or palette; and the todo list sits in a plain box above the composer that pushes the chat up instead of covering it.
- **Sharper failure talk.** A reply cut off by the model's own output limit says so, instead of claiming the context window was exceeded.
- **Signing out on the web signs you out.** Reloading app.tryzwork.app no longer signs you straight back in after you sign out.

### Fixes
- **The composer shows itself again.** The dictation glow clipped everything outside its box, so the composer's outline and its menus vanished or were cut off; it now clips only while listening.
- **Scheduled tasks work on a fresh install.** A task runs on whichever model is set up rather than an unsigned-in default, and when none is, the Inbox says to sign in or add a key — once, not every run.
- **Made pictures stay made.** Generated images kept disappearing when you reopened the chat; the image call's details are now saved by the code path that actually runs it.
- **Sidebar documents stop guessing.** The per-turn note offers a sidebar document as an option instead of reading "photograph" as a graph and overriding image requests.
- **Menus, dialogs and themes behave.** Dialogs stop at the window's height and scroll; tooltips draw above panels and flip below buttons near the top; dithered themes like Riso tint the sidebar enough to read; and the interface size slider applies when you let go instead of rescaling under the pointer.

## v0.6.1

### New
- **Setup is two questions.** Your name, then which paperwork keeps coming back. Your pick lands on the home screen ready to send, and sign-in is all you need to start; your own key stays optional in Settings.
- **Six paperwork jobs on the home screen.** Expense reports, PDF invoices into a sheet, chasing unpaid invoices, client updates, comparing two spreadsheets and filling a template.
- **Open at login.** Your first schedule turns this on, so schedules keep running after a restart. zWork starts quietly in the tray, and a switch on the Scheduled page turns it off.
- **More apps to connect.** Outlook, OneDrive, Excel, Teams, QuickBooks and Xero.
- **Approvals in the Inbox.** Connected apps now ask before they send or change anything. Scheduled runs can't stop to ask, so those actions wait in the Inbox with Approve and Don't do this.

### Improvements
- **A calmer working state.** The glow around the chat box while zWork works is gone. The thinking orb is the one sign that it's working, and it changes with what it's doing (thinking, using a tool, writing). When the reply is done, the zWork logo stands on its own without a circle.
- **Gmail works when you ask about a specific email.** zWork searches your mail for it instead of re-reading the newest 25 messages, and it can send, reply and draft again.
- **Repeating a step only stops when it gets nowhere.** zWork used to stop on the third identical step even when each one returned something new. Now it only steps in when the same step keeps returning the same result: first it's asked to try something else, and only then does the run stop.
- **Browser steps are more reliable.** Reading a page with a script works again, a click that opens a new page counts as done, and zWork acts on the browser window you last used.
- **Fewer wrong turns.** File paths missing your home folder ("/Desktop/a.pdf") are found, and if you don't answer a question in time zWork stops and asks again instead of guessing.
- **zWork checks its work before saying it's done.** It reads back what it wrote, makes sure every item is there once and the totals add up, and looks into any figure that stands out before reporting it.
- **Spreadsheets are checked.** Every formula is calculated and errors are reported, and a workbook with formula errors isn't delivered.
- **Paperwork runs are lighter.** Tools for research, deploying and building apps only load when you ask for them.
- **Schedules run side by side, and late runs say so.**
- **Scheduled, Projects and Inbox are rebuilt.** Scheduled shows each task in plain words ("Weekdays at 8:00 AM · next tomorrow at 8:00 AM"), with a switch to pause it, Run now, and four ready-to-edit ideas when nothing is scheduled yet. Projects open to their chats, instructions and files side by side, and you can rename, star or delete a project from its page. The Inbox puts what needs your OK first, then today, yesterday and earlier, and dismissing something can be undone for a few seconds.
- **A clearer Analytics page.** Messages today, this week and all time up top; your plan limits as a share used, with a note when one is almost used up; a daily chart and a past-year calendar you can hover for each day. If you're signed out it asks you to sign in instead of showing an error.
- **Settings look the same everywhere.** One hover and selected style, the same buttons, switches and status labels in every section, warnings and errors in the app's own colors, and no more boxes inside boxes.

### Fixes
- **No more false 'grant CuaDriver access' warnings.** Any desktop step that failed for an ordinary reason (a window not found, a button that had moved) showed a permissions warning, even with every permission granted. The warning now only appears when a permission is really missing.
- **New scheduled tasks run on time.** A task you created or changed didn't get its next run until zWork restarted, so it could sit there without running. It now gets one as soon as you save it.
- **Project files keep their names and zWork uses them.** Files you added to a project showed up under a scrambled name, couldn't be opened from the list, and weren't mentioned to zWork in the project's chats. They now keep the name you gave them, open with a click, and zWork is told about them in every chat in the project. Adding a file with the same name as one already there keeps both.
- **Your first job comes back as the file you asked for.** If you started while first-time setup was still running, zWork could hand back a text file instead of Excel and keep doing that on its schedule. It now waits for setup to finish. Scheduled runs also report only what they actually did.
- **Windows updates finish again.** Updating could stop on "Error opening file for writing … zwork-backend.exe" because zWork's background process kept running while the installer tried to replace it. The installer now closes it first, and zWork clears a leftover one when it starts.
- **Windows layout makes sense again.** The chat title, Versions and Export are back in the chat pane instead of a strip over the sidebar, search and the sidebar toggle share the logo's row instead of floating over an empty strip, and the window buttons sit in the pane's corner. Shortcuts read Ctrl+K, Ctrl+N and so on instead of Mac's ⌘.
- **The agent can run commands on Windows.** It used bash, which Windows doesn't have, so every command step failed; it now runs PowerShell there, and recursive deletes, disk and shutdown commands, and downloaded scripts ask before running.
- **Windows and Linux get the whole app, not just macOS.** Computer use (opening apps, reading and clicking their controls, sharing a window) works there. The built-in Python and Node install there too, so Word and PDF export, office editing and `npx`/`uvx` connectors work. Scanned PDFs are read with OCR (built into Windows; on Linux once tesseract is installed), and old `.doc` and `.rtf` files open.

## v0.6.0

**The agent engine, rebuilt.** zWork now runs a Rust port of pi's agent core, speaks to 200+ model providers, and works with the skills, commands, instructions and MCP servers you already set up for other agents.

### New
- **Native MCP connectors.** Persistent stdio, Streamable HTTP and SSE sessions. Add a server by command, URL or pasted config, or import the ones you set up in Claude, Cursor, VS Code or opencode. App connectors through Composio stay one click, no OAuth app to register.
- **Web fetch.** Pages come back as clean markdown with absolute links; long pages spill to a file the agent can read in parts.
- **Rust agent engine (pi port).** The agent loop is a function-for-function Rust port of pi's agent core: durable runs that survive a crash or restart without re-billing, compaction that keeps long jobs going, steer / follow-up messages while the agent works, forkable chats, and sub-agents that run in parallel.
- **Works with what you already have.** Skills, slash commands, `AGENTS.md` / `CLAUDE.md` instructions and MCP servers set up for Claude Code, Codex, opencode or pi load in zWork unchanged. Type `/` for every command and skill.
- **Any model.** 200+ providers from the models.dev catalog over OpenAI, OpenAI Responses, Anthropic and Gemini wire formats, plus your Claude Code login.
- **Reads every office file.** PDFs (including scans, via on-device OCR), Word, Excel, PowerPoint and OpenDocument open natively; web pages come back as clean markdown.
- **Built-in Python and Node.** Installed on first launch (checksum-verified), so document skills and `npx`/`uvx` connectors work on a stock Mac with nothing else to install.
- **Integrated Windows title bar.** The Windows build no longer stacks the app under a native, mismatched title-bar strip. The window ships undecorated (`tauri.windows.conf.json`) and a new `TitleBar` component owns the top chrome: a full-width strip in the surface color (the sidebar/frame fill, so the window edge, sidebar, and pane seams read as one continuous surface) hosting the search + sidebar-toggle controls, the active chat's title and metadata (rename, message count, export menu, a working pulse) — or the current view's name on non-chat screens — with Windows-style minimize/maximize/close caption buttons at the right edge. Empty strip space drags the window and double-click toggles maximize. The chat pane starts below the strip and ChatView drops its in-pane header there, so there's one continuous bar instead of two stacked ones. Boot/login/onboarding screens carry their own drag strip + caption buttons. macOS (native traffic-light overlay), Linux (native decorations), and the web build are unchanged.
- **Working-state border beams.** The chat input glows with a circling border beam ([border-beam](https://libraries.dev/beam.html)) whenever the agent is working — slowed to a 3.5s revolution (the 1.96s default's crossings read as jumps) and boosted in strength — and the send/stop button gets a spinning beam ring that exists only while the button is in Stop state (the send button stays matte). Both adapt to light/dark theme and follow `prefers-reduced-motion`.
- **zWork picks the model.** The hosted lineup is now zWork, which sends everyday work to a fast model and moves genuinely hard or stuck tasks to a stronger one, and Apex, the smartest model, on Pro and Max. Free plans get 3 harder tasks a month; every hosted model reads images.
- **Effort control.** Choose Low to Max in the model menu to trade speed for depth.

### Improvements
- **Steps read in plain language.** "Read expenses.csv", "Ran Python script clean.py", "Used Gmail: send email" instead of raw tool names.
- **Ask mode pauses before the agent changes your own files.** Work inside the zWork workspace runs freely; edits anywhere else wait for your OK.
- **The status checklist folds itself** once every item is done, so it no longer sits over the answer.
- **Local credentials show the model they run** (for example "DeepSeek V4 Pro").
- **The attach picker accepts Office, iWork and zip files.**

### Fixes
- A reply that reconnects after a dropped connection no longer repeats earlier messages or shows the hidden context sent with your message.
- A dropped model stream retries with a 2 second backoff instead of ending the reply blank.
- A reopened chat whose run failed before answering says so instead of showing an empty reply.
- Reopened chats turn saved documents back into documents instead of showing the raw marker.
- Dollar amounts render as text, not math.
- Document dividers use the line color in dark mode.
- The release version check no longer requires the removed Homebrew cask.

## v0.5.2

**Ship-readiness pass: stability, security, Ollama, and permission UX.**

### New
- **Ollama integration works end-to-end.** Model discovery was broken in three independent ways (SSRF guard rejected the default empty URL, double-`/v1` path, response-shape mismatch) — clicking "Load models" always errored or showed an empty list. Rewritten to use Ollama's native `/api/tags` endpoint with a correct response mapping. Models now **auto-load** the moment you pick the Ollama credential. Embedding-only models are filtered out.
- **Pull Ollama models in-app.** New `POST /api/ollama/pull` endpoint streams download progress from Ollama's `/api/pull` as SSE. The Settings panel has a pull input with live progress (`downloading — 42%`, `success`) and auto-refreshes the model list on completion. Zero-config: empty base URL defaults to `http://localhost:11434`.
- **Crash reporting foundation.** Panic hooks in both the sidecar backend (`~/.zwork/logs/crashes.jsonl`) and the Tauri host (`host-crashes.jsonl`) capture payload, location, thread, and backtrace. Previously, native crashes vanished silently.
- **Secrets: file-only storage — Keychain support removed.** BYOK API keys live in `secrets.json` (mode 0600) in the app's data directory, the only store on every platform. The staging Keychain integration prompted for the login password on every settings reload (~20 dialogs at launch, more on each tab switch): zWork is ad-hoc signed, so its keychain identity changes with every build and "Always Allow" grants never persist. The sidecar now contains no Keychain code at all (no direct `security-framework` dependency), making prompts impossible by construction. Keychain support returns only with a stable Developer ID signature.
- **Legal docs.** Privacy Policy and Terms of Service added (`legal/`), with in-app links in Settings.

### Fixes (permissions — the "granted but shows Required" bug)
- **Permission status now updates after you grant.** The `LAST_PERMS` cache was write-once and never invalidated, so granting in System Settings and returning to zWork kept showing the old "not granted" state until restart. Now has an 8s TTL with live re-read when the driver is up.
- **Warm-up no longer poisons on slow driver start.** A transient failure on first contact permanently returned "CuaDriver isn't running" until manual re-click. The guard now resets on failure so later polls retry.
- **Accessibility grant deep-links to System Settings.** Previously the AX grant button relied on macOS re-raising the driver's prompt, which it won't after first launch — so it could silently do nothing. Now opens the Accessibility pane directly.
- **Stale-cache fix on driver restart.** `teardown_driver` now invalidates the permission cache so a fresh read happens on the next poll.

### Fixes (stability)
- **Mutex poison immunity.** 22 `std::sync::Mutex` lock sites across the agent loop, watchdog, and CUA cache converted to poison-tolerant access. A single panicked thread no longer cascades into permanent process-wide deadlock.
- **Agent no longer crashes on transient chatstore read failure.** `chatstore::get().unwrap()` → graceful fallback with a warning.
- **Context-overflow recovery wired in.** `is_context_overflow_error` and `force_compact_conversation_history` were written to recover from `context_length_exceeded` 400s but never called. A long conversation no longer dead-ends when it crosses a model's real window — it force-compacts and retries once.

### Fixes (overlay)
- **Custom shortcut now works on every launch.** Previously reverted to `Ctrl+Alt+Space` until you opened Settings, because Rust can't read localStorage. Now re-registered on main-window boot.
- **Keybindings cheatsheet shows your actual shortcut** instead of the hardcoded default.

### Fixes (Composio / Gmail)
- **Gmail pagination.** "Check my email" no longer drowns the model on a busy inbox. Default page is 25 (metadata-only, no HTML bodies), `nextPageToken` is surfaced, and the prompt teaches the model to keep paging until exhausted — so nothing gets missed. Paging is scope-aware (doesn't restart at page 1).

### Fixes (Share Window)
- **"Share window" button hidden on Windows/Linux** where it returned "No windows found" (capture is macOS-only via CoreGraphics).

### Infrastructure
- **Code-signing + notarization CI scaffolding.** The release workflow now wires `APPLE_SIGNING_IDENTITY` / `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID` for macOS (notarytool submit + staple) and `WINDOWS_CERTIFICATE_THUMBPRINT` for Windows Authenticode. Entitlements plist added. All optional — unsigned builds still work; reviewers see warnings when secrets are missing.
- **Version bumped to 0.5.2** across `package.json`, `tauri.conf.json`, `Cargo.toml`, `Casks/zwork.rb`.
- **4 cargo warnings eliminated** (dead code, needless mut).

## v0.5.1

**Windows parity pass + native Share Window capture.**

### New
- **Share Window (macOS).** The overlay's window picker now captures windows natively through the Tauri host (CoreGraphics) using zWork's own Screen Recording grant — no cua-driver dependency — and routes the screenshot to zwork-vision.

### Fixes (Windows)
- **Scroll-dead zones removed.** The `app-region: drag` CSS rules were dropped: WKWebView ignores them, but WebView2 treats such elements as window caption and swallows all mouse input over them — including wheel events — which made drag-region areas (Settings header, top bands, sidebar base layer) unscrollable on Windows. Dragging still works via the `data-tauri-drag-region` attribute, which wry handles natively.
- **Consistent typography.** Inter (variable) is now bundled and leads the `font-sans` stack, so Windows/Linux render the same typeface and metrics as macOS instead of falling back to Segoe UI (which also ignored the Inter-specific `ss01`/`cv11` feature settings).
- **Opaque main window on Windows.** A `tauri.windows.conf.json` overlay disables main-window transparency there — transparency cost the native DWM frame (no drop shadow, no Win11 rounded corners) and existed only to serve macOS vibrancy.
- **Sidebar translucency gated to macOS.** On Tauri Windows/Linux there is no compositor blur behind the window; the CSS `backdrop-blur` fallback rendered as a flat slab (black under VMs). The toggle is hidden and the effect forced off on those platforms.
- **Visible scrollbars.** Windows now keeps a faint scrollbar thumb at rest instead of the macOS-style hover-only thumb, restoring scroll affordance.

### Fixes (all platforms)
- **Window drag no longer hijacks interactive children.** `onDragMouseDown` now walks `closest()` past buttons, inputs, textareas, and `[data-no-drag]` before starting a native drag, so drag-selecting text or pressing-and-moving on sidebar items no longer moves the window.

## v0.5.0-beta.12

**Fix: friendly agent error messages instead of bare upstream HTTP status.**

### Fixes
- **Upstream failures now surface actionable text.** When the cloud router reports `router_upstreams_failed` (every model provider down), 502/504 gateway errors, 429 rate limits, 401/403 auth problems, or plain connection failures, the agent translates them into guidance the user can act on instead of a bare `upstream HTTP 502 Bad Gateway`. Retries-exhausted errors get the same friendly treatment. Unknown errors still fall through with the original message and response body so nothing is hidden. (#163)

## v0.5.0-beta.11

**Fix: retry transient gateway errors instead of giving up.**

### Fixes
- **502/504/500 gateway errors are now retried** with backoff before surfacing an error, instead of failing the turn on the first transient blip. (#161)

## v0.5.0-beta.10

**Fix: React error #300 crash.**

### Fixes
- **Moved hooks before early returns** in the affected components, eliminating the React error #300 ("rendered fewer hooks than expected") crash. (#159)

## v0.5.0-beta.9

**Agent todo panel, desktop/browser automation robustness, and another round of window-chrome fixes.**

### New
- **Agent-maintained todo panel.** A new `update_todos` tool lets the agent keep a live todo list for its current task; the UI renders it in a right-side TodoPanel that auto-opens on the first batch and updates in place as steps are marked in progress or completed. Toggle with `Cmd+J`. (#158)

### Fixes
- **Desktop/browser automation robustness and agent shape routing** — hardening across the cua-driver desktop-control path and the embedded Chrome extension bridge. (#158)
- **Sidebar translucency restored.** The earlier "stop the top bar going translucent" fix had made the root container always opaque, blocking desktop vibrancy from reaching the sidebar. Opacity is now scoped per segment: the sidebar column goes translucent while the reading pane never bleeds. (#158)
- **Top bar reworked.** The dedicated drag "chin" is gone — the window drags from the exposed translucent seams and a 38px band at the top of the main pane (skipped over active chats so the chat header sits at the true top). Search (`Cmd+K`) and the sidebar toggle are now floating window-level controls next to the traffic lights. (#158)

## v0.5.0-beta.7 / v0.5.0-beta.8

**Skipped.** No releases were cut for these version numbers — versioning jumped directly from v0.5.0-beta.6 to v0.5.0-beta.9.

## v0.5.0-beta.6

**UI overhaul: calmer theme system, redesigned titlebar, and a draggable window that finally feels right.**

### Window & layout
- **New full-width top strip owns window dragging.** A single 22px transparent strip at the top of the window carries the sidebar collapse button (fixed next to the macOS traffic lights, so it never jumps when the sidebar toggles) and is the one consistent draggable edge across the whole window. Replaces the previous per-view "overlay" drag pattern where each header had its own hit-and-miss drag region.
- **Sidebar collapse state now persists** across launches (`localStorage["zwork:sidebar-open"]`) instead of always resetting to open.
- **Collapsed sidebar icon spacing fixed.** Footer icons now center-align with the nav icons above them, and padding/gap no longer mismatch between nav and footer.
- **Cleaned up the dead `.titlebar-drag` class** across Settings, ArtifactPanel, Onboarding, LoginScreen, and ChatInput — it was an Electron-ism WKWebView ignores. Onboarding and Login (which render as full-screen gates without the top strip) now use the real `startDragging()` handler.
- **Reduced excessive top padding** (128px → 32px) on Analytics, Plan, and Connectors pages now that the top strip handles traffic-light clearance.

### Theme system (OpenCode-inspired)
- **Alpha-overlay borders.** Borders are now translucent overlays (black in light mode, white in dark) via the new `--border-overlay` token and `border-edge` / `edge-strong` / `edge-muted` Tailwind colors, plus `.hairline-ring` and `.focus-ring` elevation utilities. A border adapts to whatever surface it sits on instead of reading as a harsh fixed-color line.
- **Fixed surface contrast across all dark themes.** Tightened `paperRaised` jumps so the chatbox no longer glares — Catppuccin Mocha's raised surface went from +39pt above base to +19pt; same treatment for Atom One, Dracula, Tokyo Night, Gruvbox, Nord, Monokai, and Aura. Split every duplicate `inkMuted === inkFaint` pair so text hierarchy has three distinct steps.
- **Fixed light-mode flatness.** Parchment light `paper-soft` / `paper-raised` were *lighter* than base (the OpenCode mirror rule says raised surfaces should step *darker* toward the foreground in light mode) — corrected.
- **Chatbox redesigned.** Now matches the page fill (`bg-paper`) with elevation from a hairline ring and focus from an accent-tinted ring, instead of being a visibly different-colored box.
- **Deleted dead `bubble` / `bubbleFg` tokens** from the `TokenSet` interface, all 14 presets, the theme mapper, and Tailwind config — they were defined but used nowhere.

### Translucency
- **Switched native macOS material from `FullScreenUI` to `Sidebar`** (the most-muted NSVisualEffectMaterial — what Finder/Mail use). Real desktop bleed-through but text stays crisp.
- **Raised the CSS fallback opacity** from `/70` to `/85` for non-vibrancy platforms.
- **Top strip is no longer translucent** — it's transparent and vanishes into whatever column is below it.

### Other fixes
- **Stray scrollbars on the landing chatbox** — the textarea's scrollbar gutter no longer lights up on hover. Added `[scrollbar-width:none] [&::-webkit-scrollbar]:hidden` to the chatbox textarea (the global hover-thumb rule remains for actual scroll containers).
- **Replaced the desync-prone CSS `zoom` with native webview zoom** (`getCurrentWebview().setZoom()` on Tauri, `transform: scale()` browser fallback) — fixes the broken text-selection rectangles. New `lib/zoom.ts` with `zoomIn` / `zoomOut` / `zoomReset`, persisted to `localStorage["zwork.zoom"]`.
- **Added `core:window:allow-start-dragging` and `core:webview:allow-set-webview-zoom`** to the Tauri capabilities — the missing permissions were silently breaking window drag and native zoom.

## v0.5.0-beta.5

**Fix: revert secret store to plaintext file I/O — eliminates keychain prompts.**

### Fixes
- **Removed the `keyring` crate entirely.** The secret store is back to pure plaintext file I/O (`~/.zwork/secrets.json`, 0o600) — exactly as it was in v0.5.0-alpha.19, before the regression was introduced. The backend no longer touches the macOS Keychain, Windows Credential Manager, or Linux Secret Service, so there are zero OS keychain authorization prompts on startup or anywhere else. This reverts the regression that was inadvertently bundled into the beta.2 release.

  Beta.3's in-process cache and beta.4's file-first-with-keychain-fallback were both over-engineered partial measures. The correct fix was to remove the keychain code altogether and return to what worked: a single plaintext file, no OS integration, no prompts.

  Secrets now live only in `~/.zwork/secrets.json`. If you previously stored keys in the keychain (via a beta.2/beta.3/beta.4 build), they are not migrated — re-enter your API key once in Settings after upgrading.

## v0.5.0-beta.4

**Fix: macOS keychain prompts — for real this time.**

### Fixes
- **Secret store now file-first (matching the Python backend).** The sidecar reads credentials from `~/.zwork/secrets.json` before ever touching the OS keychain, eliminating the keychain authorization prompts entirely on the read path. The keychain is now only a fallback for credentials missing from the file, and a best-effort sync target on writes. This restores the Python backend's `"file"` default mode (commit `16cc9a4`), which the Rust rewrite had inadvertently discarded in favor of keychain-first reads.

  The first launch after upgrading transparently migrates any existing keychain credentials into `secrets.json`, so file-first reads have data to find and never fall through to the keychain. After that one-time migration, the keychain is not consulted on reads at all — no prompts, ever.

  (Beta 3's in-process cache was a partial measure that only reduced prompt count; this is the actual fix. The cache has been removed since it's no longer needed.)

## v0.5.0-beta.3

**Fix: repeated macOS keychain prompts on startup.**

### Fixes
- **Keychain authorization prompts on startup** — the sidecar now caches resolved keychain values for the process lifetime, so the OS keychain is queried at most once per credential per process start. Previously, every `settings::load()` call re-read all 11 known credentials from the keychain, and the frontend bootstrap fired 3 concurrent endpoint calls — producing ~33 `"zwork-backend wants to use your confidential information stored in 'zwork'"` prompts on launch, with ~11 more on every chat turn and scheduler tick. Cache is kept coherent with `keyring_set` / `keyring_delete` so writes/deletes still take effect immediately.

## v0.5.0-beta.2

**UI polish, navigation fixes, and connector branding fixes.**

### Fixes
- **Back arrow on project chats** — the "back to project" arrow in the chat header now appears immediately when a chat is started from a project (previously it only showed after reloading the chat, because the project context wasn't carried onto the optimistically-created chat object).
- **Connector logos render correctly** — brand marks on the Connectors page were showing as solid colored squares because the CDN-hosted SVG `mask-image` was blocked by the Tauri CSP on macOS/Windows webviews. Logos are now inlined as SVG paths, eliminating the network fetch and CSP interaction entirely. Also refreshed the GitHub brand color to the current `#181717`.
- **`Cmd/Ctrl+S` toggles the sidebar** — new keyboard shortcut (alongside the existing `Cmd/Ctrl+\`) with `preventDefault` so the browser's "Save Page" dialog no longer fires. Documented in the keyboard shortcuts cheatsheet.

### Documentation
- New `docs/INTEGRATIONS.md` covering the Composio connector architecture, the full data flow, and a step-by-step checklist for enabling new toolkits (e.g. Linear). Documents that the "linear is not yet configured" error is a Composio dashboard auth-config task, not a code gap — the integration plumbing is complete and identical to the working apps.

## v0.5.0-beta.1

**Scheduled agents, app integrations, and a Rust-native backend rewrite.**

This release turns zWork from a chat assistant into a persistent agent: it can run jobs on a schedule, reach into your real apps, and control the desktop — all on a rewritten Rust backend.

### Backend rewrite
- **Local engine is now Rust (Axum).** The Python/FastAPI sidecar has been replaced by a native Rust sidecar (`sidecar-rust/`) — faster startup, lower memory, no Python runtime to ship. Same HTTP surface and chat UX.
- Structured agent logging preserved: run-scoped lifecycle events alongside per-turn `request`/`tool_call`/`finish` trace in `agent.jsonl`.

### New capabilities
- **Scheduled agents** — define recurring tasks (every N minutes, or daily at HH:MM on selected weekdays); a background scheduler fires them on their own and posts results to the inbox. Includes a "Run now" button and free-tier task cap.
- **Inbox** — a dedicated surface for scheduled-task output (summaries, flags, errors), with read/unread and delete.
- **Composio integrations** — connect Gmail, Calendar, Slack, and hundreds more; their actions are exposed to the agent as `composio__*` tools. The platform API key is proxied through zWork Cloud and never touches the client.
- **MCP runtime** — any stdio MCP server from `~/.zwork/mcp.json` (Claude-Desktop shape) is loaded and exposed as `mcp__<server>__<tool>` tools.
- **`desktop_office` tool** — semantic `.docx`/`.xlsx` editing without a GUI.
- **`deploy_web_app` tool** — serves a local web app (npm dev or static) and returns a live URL.

### Desktop & browser control (carried forward from alpha.13)
- cua-driver for native macOS automation (capture AX tree, click, type, scroll, keys).
- Embedded Chrome bridge for element-level browser automation.

### Docs
- README and architecture docs updated to reflect the Rust backend and the new feature surface.
- Roadmap refreshed to v0.5.x.

## v0.5.0-alpha.19

**Critical fix: the app no longer silently terminates on every message.**

- Fixes a regression introduced in v0.5.0-alpha.18 where every message terminated instantly — no response, no error, no loading state. The agent harness had been switched to a `goose` subprocess that exited with code 1 on launch for all models (zWork Pro / Flash / Vision).
- Restored the proven native `stream_llm` agent loop (unified `LlmEvent` layer, per-protocol Anthropic/OpenAI parsers, loud tool-JSON failure). DeepSeek v4 Pro responds and streams again.
- Removed the goose subprocess scaffolding (stdio MCP bridge and `mcp` subcommand). Live tool activity, permission gating for destructive tools, and single-source chat history are restored.
- Preserved structured agent logging: run-scoped `turn_start` / `provider_resolved` lifecycle events alongside the per-turn `request` / `tool_call` / `finish` trace in `agent.jsonl`.
- Updated version to 0.5.0-alpha.19.

> ⚠️ If you installed v0.5.0-alpha.18, update to this build — alpha.18 cannot respond to any message.

## v0.5.0-alpha.13

**Desktop control via cua-driver, embedded browser bridge, redesigned overlay.**

- Integrated cua-driver for background macOS desktop control: capture AX tree, click by element index, type, scroll, keyboard shortcuts
- Replaced dctl CLI wrapper with 17 structured tool schemas: `desktop_capture`, `desktop_click`, `desktop_type`, `desktop_scroll`, `desktop_key`, `desktop_focus`, `desktop_list_apps`, `desktop_wait`, `browser_navigate`, `browser_snapshot`, `browser_click`, `browser_type`, `browser_eval`, `browser_scroll`, `browser_screenshot`, `browser_tabs`
- Embedded zbctl WebSocket bridge directly into zWork Rust backend — no Python daemon required. Chrome extension connects to ws://127.0.0.1:8787/ws
- Bundled cua-driver as Tauri sidecar binary, extension as app resource
- Redesigned global overlay (Cmd+Ctrl+Space) with clean command bar, scale+fade animation, theme-aware design tokens
- Updated system prompt with capture→act workflow guidance, desktop vs browser tool selection
- Removed dctl dependency from CI pipeline
- Updated version to 0.5.0-alpha.13

## v0.4.0-beta.2

**Migrated to pruned Hermes backend agent engine, added Ollama Cloud vision routing, and enhanced test resilience.**

- Migrated sidecar backend execution loop to a clean, de-branded version of the Hermes Agent engine.
- Integrated server-side routing for vision-capable models (e.g. `gemma4:31b-cloud`, `llama-3.2-90b-vision`) to run across multiple Ollama cloud providers.
- Connected Groq provider for specialized text model routing (`meta-llama/llama-4-scout-17b-16e-instruct`).
- Made local unit test suites resilient to external Yahoo Finance rate-limiting or network connection drops by skipping test runs gracefully on 429 errors.
- Cleaned up frontend references, verified version alignment across all configs, and updated Tauri packages.

## v0.4.0-beta.1

**Rich document editor, spreadsheet suite, interactive sandbox, and code execution previews.**

- Added full WYSIWYG document editor with formatting tools and export actions.
- Integrated advanced spreadsheet component with formulas and CSV import/export.
- Implemented interactive HTML/SVG code execution sandbox previews directly inside the Artifact view.
- Added dark stock candlestick chart playground and Yahoo Finance `get_stock_data` agent tool.
- Fixed memory leaks in chat viewport exports, centralized Tauri platform checks, and set up beta release channel pipelines.

## v0.4.0-alpha.19

**Project chat embedding, UI cleanup, and connector logo fixes.**

- Fixed project chats to render inline within the project page instead of navigating to the normal chat view
- Added `ProjectChatThread` component with full message rendering, activities, error banners, and retry/settings buttons
- Removed per-project Memory card — global memory in Settings is now the single source of truth
- Removed per-project Timeline card to reduce clutter
- Replaced generic browser `confirm()` with a custom styled delete confirmation modal for project files
- Fixed connector brand logos to use Simple Icons CDN via jsDelivr for accurate, up-to-date brand marks
- Added admin dashboard cost tracking (prompt/completion tokens and estimated API cost per user)
- Added web mode Pro model support (`zwork-pro` → `deepseek-v4-pro` routing)

## v0.4.0-alpha.18

**Auto-diagnosing command runner, hardware detection, and academic research paper writing tools.**

- Added command failure auto-diagnostics (`_diagnose_command_failure`) inside the `run_command` tool to detect and recommend fixes for missing packages, binary path failures, blocked ports, permission issues, and out-of-memory errors.
- Added `detect_hardware` tool to query GPU (NVIDIA CUDA, Apple MPS) and CPU thread count.
- Added `check_novelty` tool to compute Jaccard keyword overlap similarity against literature databases for a research hypothesis.
- Added `review_paper` tool to analyze structure, count placeholders, and score paper quality.
- Added `write_research_paper` tool to autonomously execute literature search, build verified bibliographies, and compile structured Markdown/LaTeX paper drafts.
- Fixed unit test suites (`test_chatstore`, `test_compaction`, `test_projects`, `test_secretstore`, `test_skills`, `test_taskstore`) to align with actual Python module API signatures.

## v0.4.0-alpha.9

**Fix auto-updater relaunch WebKit crash on Linux.**

- Unset `WEBKIT_EXEC_PATH` environment variable when using system WebKitGTK to prevent relaunch process spawn crashes on Linux.

## v0.4.0-alpha.8

**Task & Calendar Cockpit, Fine-Grained dctl Tools, and Production Readiness.**

- Added toggleable Task & Calendar Cockpit drawer (Kanban board & daily agenda) via Cmd+J/Ctrl+J.
- Upgraded desktop control with fine-grained dctl tools (dctl_system, dctl_ui, dctl_browser, dctl_office).
- Injected dctl instruction addon into agent system prompts for precise automation.
- Handled Better Auth OAuth route resolution to prevent state mismatches.

## v0.4.0-alpha.4

**UI redesign: Connectors, Analytics, and Plan pages.**

- redesigned Connectors page with actual brand logos (Gmail, Slack, Notion, GitHub, Linear, etc.) instead of generic Lucide icons
- redesigned Analytics page with improved visual hierarchy, stat cards, and empty states
- redesigned Plan page with clearer pricing card layout and stronger typography hierarchy
- softened color palette across light and dark modes: less extreme whites and blacks, warmer neutrals
- fixed dark-mode accessibility issue where `bg-ink text-white` buttons became invisible
- added `design.md` as locked design system for app pages

## v0.4.0-alpha.2

**Hotfix: backend crash loop on fresh install / OAuth redirect.**

- fixed backend process manager killing healthy backends via `fuser -k` on every respawn — now only cleans stale processes at app startup
- added lock-guarded re-check of backend health after acquiring mutex to prevent concurrent threads from killing a freshly spawned backend
- added 5-second grace period for newly spawned backends so Uvicorn has time to bind before health checks trigger a kill

## v0.4.0-alpha.1

**Critical regression fixes: backend stability, keychain, onboarding, plan UX.**

- hardened backend watchdog: increased health-check timeout 600ms→5s, interval 10s→30s, added retry before killing to prevent mid-stream backend death
- changed default secret store to file-based storage to avoid macOS Keychain permission prompts; file store is tried first in all modes
- fixed Add Model flow silently failing: API errors are now surfaced in the form UI; reduced backend preflight attempts 20→6
- removed Pro tier gate on zWork Router during onboarding so all signed-in users can select the managed router
- wired Plan page into app routing with Stripe checkout, billing portal, and coupon code redemption UI
- added Plan navigation link to sidebar

**Advanced agent loop: subagent spawning and tool streaming.**

- added `spawn_agent` tool for explicit parallel task delegation
- added subagent spawning system with `SubagentSpawner` for concurrent agent execution
- added `ConcurrentWorkBanner` UI component showing active subagent progress
- added `tool_progress` SSE event type for streaming tool progress updates
- added `MilestoneTracker` in streaming.py for meaningful progress updates
- added subagent state tracking to frontend store with `SubagentTask` interface
- added subagent SSE events: `subagent_started`, `subagent_progress`, `subagent_delta`, `subagent_activity`, `subagent_done`

**Harness feature integration: plan mode, compaction, and project context.**

- integrated conversation compaction into chat stream (summarizes middle when >120k chars)
- added project context injection to system prompt when project_id is set
- added plan mode toggle to chat composer for read-only exploration
- added auto-approve destructive toggle to control permission gate
- added permission and compaction SSE events for UI feedback
- fixed circular import between providers.py and compaction.py

## Unreleased

## v0.3.18-beta.8

**Backend supervision and DeepSeek router hardening.**

- changed the desktop backend manager to verify local backend health instead of trusting stale child-process handles
- added a lightweight backend watchdog and broader local API readiness checks so the app can recover when the sidecar exits
- preserved onboarding completion locally and stopped Settings from re-triggering onboarding during backend outages
- stopped transient cloud session failures from clearing the desktop token
- resynced the managed zWork Router token from the active desktop session
- preserved DeepSeek thinking/reasoning payloads through Anthropic and OpenAI-compatible tool loops
- kept the hosted router on DeepSeek's Anthropic-compatible endpoint and documented the required server protocol flag

## v0.3.18-beta.7

**Hotfix for local backend streaming and real usage surfaces.**

- fixed `/api/chat/stream` returning 500 before the first SSE event by creating run IDs with the required prefix
- fixed run logging/context cleanup errors that could turn provider failures into backend failures
- added desktop chat preflight/recovery so Tauri restarts the local backend once before surfacing a connection failure
- replaced hardcoded Analytics data with live `/api/analytics/summary` usage, quota, active-run, and owner provider health data
- simplified the Settings Plan panel to show account tier, router readiness, and quota without redundant cards
- hardened PyInstaller backend packaging for keyring, sidecar, and MCP runtime imports without pulling in optional MCP CLI dependencies

## v0.3.18-beta.6

**Harness hardening, DeepSeek router release, and updater readiness.**

- moved provider API keys out of `settings.json` into a keyring-backed secret store
- kept a file fallback for environments without a usable OS keychain backend
- added migration logic so legacy plaintext keys are rewritten out of the settings file
- added regression coverage for secret storage and provider enumeration
- pinned the managed zWork Router path to DeepSeek V4 Flash
- added MCP client support with stdio server startup, tool registration, status APIs, and tests
- added project context injection, plan-mode read-only tool filtering, destructive command gating, and chat compaction
- added `web_search` for current news/research requests so the agent can answer in chat without opening browser tabs
- blocked commands that target and kill the local backend on port `8787`
- hardened desktop backend readiness by adding Tauri ensure/restart commands and longer onboarding health checks
- added release checklist coverage for rar-files PR intent and updater smoke tests
- consolidated root-level planning docs under `docs/` and `docs/archive/`
- bumped release metadata for the next signed desktop build

## v0.3.18-beta.5

**Release fallback so users can still install the latest build when the native updater is flaky.**

- added a GitHub Releases fallback in update detection so the app can still surface the newest installer
- kept the native Tauri updater path first, so normal updater installs still work when the pipeline is healthy
- wired the release workflow to publish the new beta tag and fresh installer assets

## v0.3.18-beta.4

**Design system polish and accessibility improvements.**

- added keyboard focus indicators (ring-focus) to all interactive elements
- replaced hard-coded error colors with design tokens (border-line-strong, bg-paper-sunken)
- removed console.error statements from production code
- unified hover and press states using the `.press` class across components
- simplified visual treatments (removed gradient backgrounds for cleaner aesthetic)
- improved Analytics page layout with balanced 2-column grid
- cleaned up unused imports and code
- added hover states to feature cards
- consistent error messaging across all UI surfaces

## v0.3.18-beta.3

**UI/UX refactoring for non-technical users.**

- completely redesigned LoginScreen with animated background, rotating headline, and clear feature cards
- refactored Settings Plan panel with user-friendly language, visual progress bars, and quick actions
- redesigned Analytics page to remove developer jargon and focus on user-facing metrics
- added color-coded quota indicators (green/amber/red) for at-a-glance usage status
- simplified "how limits work" explanation for regular users
- improved visual hierarchy across all auth and settings screens
- temporarily disabled non-gpt-oss-120B models on hosted server (20b, llama, mistral)

## v0.3.18-beta.2

**Router pivot, quota visibility, and updater hardening.**

- replaced the old managed Ollama path with `zWork Router` backed by Groq, Cerebras, and Mistral with ordered fallbacks
- added automatic migration for older beta installs that still pointed hosted mode at the dead Ollama cloud endpoint
- surfaced the exact routed model under assistant messages so hosted responses show the real upstream model used
- redesigned Analytics around rolling `5 hour` and `weekly` quota bars plus 7d/1m usage trends
- added a real Plan panel in Settings with hosted route status and quota runway
- normalized hosted upstream JSON responses into SSE on the server so the desktop sidecar can stream managed responses correctly
- added owner-only provider overview data in analytics, including 7-day request and token totals plus latest observed rate-limit headroom when the provider exposes it
- removed the fake GitHub fallback from update detection so the app only advertises native updates when an installable updater package actually exists

## v0.3.18-beta.1

**Beta release for real sign-in, analytics, access codes, and hosted-mode wiring.**

- added PostHog to the desktop frontend and identify/reset around cloud sign-in so auth, onboarding, update, and access-code events land in one project
- surfaced `zWork Managed` as a first-class onboarding option for signed-in users instead of burying the hosted route only in Analytics
- renamed the dev unlock flow from "coupon" to "access code" in the desktop UX and improved server error messaging for bad or missing codes
- added hosted-gateway readiness status to Analytics so the app can clearly show when the server still needs an upstream model key
- kept the managed desktop route session-backed and local-agentic: the sidecar stays on-device while model traffic can be repointed to the hosted gateway
- preserved the updater/version fixes from the alpha line so beta builds still report the bundled version and stay compatible with future update ordering

## v0.4.0 — Cloud Auth & User Tracking

**Authentication, cloud proxy, and user management.**

- Added Google OAuth 2.0 login flow with desktop popup window
- Added initial login screen (`LoginScreen`) shown before main UI when unauthenticated
- Added account section in Settings with user profile and sign-out
- Added user session persistence via localStorage
- Restored Better Auth (v1.6.9) cloud service with PostgreSQL kysely adapter
- Added PostgreSQL `users` table for tracking Google OAuth users, subscription tiers, and billing status
- Added Axum API endpoints: `GET /api/users/:google_id`, `POST /api/users`, `PUT /api/users/:google_id/tier`
- Added `oauth-callback.html` for handling desktop OAuth redirects
- Fixed Caddy routing for auth endpoints at `api.tryzwork.app/api/auth/*`

## v0.3.18-alpha.1

**Alpha release focused on auth, managed routing, analytics, and updater stability.**

- added a required desktop account gate with Google sign-in through the live server
- added desktop auth code exchange, bearer-backed managed sessions, coupon redemption, and analytics endpoints on the cloud API
- added an Analytics tab with usage stats, managed-mode controls, coupon testing, and infra links
- wired the desktop app to switch the local harness onto the managed hosted gateway while preserving local agent execution
- fixed runtime version reporting so the app shows the bundled Tauri version instead of stale package metadata
- tightened updater failure handling so native updater errors stay in-app instead of immediately punting users to GitHub
- fixed version comparison for prerelease tags so alpha builds do not break future stable update ordering
- removed invalid Tauri bundle config that was blocking desktop Rust builds altogether

## v0.3.11

- Restored macOS drag regions while removing the duplicate drag strip from Windows layouts.
- Replaced the homepage glow with the same ray background direction as onboarding, coming up from the bottom.
- Cleaned artifact rendering so the model no longer emits the stray `Text` / `Open` / `undefined` code block before artifact cards.
- Removed the hidden tooltip from the collapsed sidebar expand button.

## v0.3.10

**Make telemetry default-on and fix update handoff.**

- Enabled anonymous telemetry by default for new installs while keeping the opt-out toggle in Settings
- Removed the onboarding telemetry opt-in step so users do not have to answer it during setup
- Fixed the update card fallback so clicking it opens the release page reliably when native install is unavailable
- Added a visible opening state so the updater does not appear to do nothing after a click

## v0.3.9

**Remove broken landing particles and add anonymous analytics opt-in.**

- Removed the broken landing particle renderer and the duplicate top drag strip
- Added an explicit anonymous analytics opt-in with a clear privacy disclosure
- Added anonymous telemetry for app open/close, active session time, onboarding completion, chat turn counts, settings changes, and update success/failure
- Kept message content, files, API keys, screenshots, and paths out of telemetry

## v0.3.8

**Fix Windows backend startup encoding.**

- Forced the backend process to use UTF-8 I/O on Windows so startup logs cannot crash the packaged Python server
- Changed the startup banner to ASCII-safe text so the backend can launch cleanly under cp1252 consoles
- Applied the UTF-8 environment settings to both packaged and dev backend launchers

## v0.3.7

**Tighten updater UX and fix app shell shortcuts.**

- Added visible version info in Settings
- Simplified the update card copy and layout to a compact current-version -> latest-version prompt
- Added real in-app updater progress states so Update now no longer appears to flash and reset
- Added a post-update changelog notice after relaunch
- Fixed the duplicate `Cmd+K` handler that could immediately close search
- Added a dedicated top drag strip so the window is easier to move

## v0.3.6

**Remove chat-load flashes and harden long-running streams.**

- Removed the centered loading-card transition when sending the first message from the landing screen
- Slowed the rotating in-thread working copy to a 5-second cadence instead of rapid cycling
- Added SSE heartbeat events and stricter stream finalization so long skill/tool turns do not silently die in the UI
- Tightened the landing logo-particle field into a denser square composition instead of stretching it across one axis

## v0.3.5

**Fix landing particle renderer boot.**

- Fixed the landing particle canvas initializing at `0px` height in fill mode, which could make the home screen look blank
- Kept the particle renderer code-split so the landing fix does not bloat the main app bundle
- Preserved lower-motion behavior without falling back to a fully static logo

## v0.3.4

**Harden desktop state isolation and chat streaming.**

- Isolated packaged desktop state from `~/.zwork` so installed builds no longer inherit local dev/session data
- Turned dropped local chat streams into in-app backend errors instead of surfacing raw `TypeError: Load failed`
- Kept onboarding on `LightRays` while restoring the logo particle backdrop on the empty home screen

## v0.3.3

**Patch macOS backend resource path and onboarding visual.**

- Swapped onboarding to the React Bits LightRays visual backed by `ogl`
- Fixed the macOS universal backend launcher for Tauri's nested resource path
- Kept the onboarding headline centered in the left visual area

## v0.3.2

**Patch universal macOS backend launch and restore optimized onboarding dither.**

- Replaced the lipo-merged macOS backend with an architecture-selecting launcher
- Shipped both Intel and Apple Silicon backend binaries inside the universal app
- Restored the onboarding dither as a low-resolution canvas renderer instead of WebGL
- Centered the “Your agent for…” visual within the left onboarding area
- Added backend readiness retry and clearer onboarding setup errors

## v0.3.1

**Patch onboarding performance and first-run model setup.**

- Replaced the onboarding WebGL dither background with a lightweight CSS backdrop
- Restricted the pre-v1 Ollama path to MiniMax M2.7 Cloud
- Repaired stale/default model selection after onboarding and provider refreshes
- Persisted onboarding completion before personalization generation can fail or stall
- Improved onboarding headline spacing and card readability

## v0.3.0

**Pre-v1 desktop release for macOS, Windows, and Linux.**

- Added a macOS universal release path for one DMG across Intel and Apple Silicon
- Hardened GitHub Actions release artifacts and updater manifest generation
- Simplified install scripts for non-technical users
- Reduced landing screen animation cost to keep first-run and chat entry responsive

## v0.2.2

**Fix Linux AppImage startup crash on WebKitGTK.**

- Added Linux WebKitGTK fallback environment flags at startup
- Fixed packaged backend imports so the release binary starts cleanly under PyInstaller
- Kept the updater/release flow aligned with signed GitHub Releases

## v0.2.0

**Cross-platform support — now available on Windows.**

- Added Windows distribution (NSIS installer) alongside Linux and macOS
- Added GitHub Actions CI to build all platforms automatically on release
- Fixed cross-platform issues in the desktop shell (paths, environment variables)
- Improved update card on the landing page with clearer download button
- Artifact mode now defaults to off for cleaner chat experience
- Added browser tooling guidance to agent instructions
- Updated README and docs for non-technical users

## v0.1.0

**Initial release.**

- Chat-first desktop AI assistant
- Local file and command workflows
- Reusable skills library
- Streaming output with activity updates
- Settings for models, credentials, and personalization
- Linux AppImage packaging with one-command install
