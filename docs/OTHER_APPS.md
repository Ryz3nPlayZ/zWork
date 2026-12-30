# Other AI apps on this computer (OpenCode)

A chat can be answered by the OpenCode a person already has installed. Settings
→ Models shows a "Use OpenCode" card when it is found; once on, OpenCode is in
the model menu under the message box.

## How it works

zWork starts the program (`opencode acp`) and talks to it over its input and
output with the Agent Client Protocol. The app signs in and pays with its own
account. **zWork never opens, copies or asks for that sign-in**, and that is the
rule for any app added here.

| Piece | File |
| --- | --- |
| Finding, starting and talking to the app; Settings endpoints | `sidecar-rust/src/acp.rs` |
| Turning what it says into a reply, permissions, going on with a conversation | `sidecar-rust/src/agent/harness_turn/other_app.rs` |
| The Settings card | `app/src/components/OtherApps.tsx` |
| The stand-in used by tests | `app/e2e/fake-opencode.mjs` |

One message is one model call to the rest of the backend, so Stop, queued
messages, reopening a chat mid-reply and saving work as with any model.

## Rules it keeps

- **Permissions are zWork's.** OpenCode changes files and runs commands without
  asking by default. zWork tells it to ask, and `decide()` answers with the same
  rules as zWork's own steps. Plan mode allows only steps that read. Don't rely on
  `deny` in the rules sent along: a person's own OpenCode settings can reorder them.
- **Folder settings are ignored** (`OPENCODE_DISABLE_PROJECT_CONFIG`): a folder
  someone else made could otherwise start programs.
- **Chats only.** Scheduled jobs, email jobs, backups, chat names, memory and
  helper agents never use it (`resolve_model` says "not configured" for it).
- **Never sent twice.** One call may already have done work, so a failure is
  shown in plain words and not retried.
- "Hide keys and card numbers from AI models" applies. The app then only knows
  the stand-in (`[[card-1]]`), also in files it writes.

## Not included yet

- zWork's connected apps, skills and memory inside OpenCode.
- Claude Code and Codex: the same protocol exists for both, but their makers'
  terms on using a subscription this way aren't clear. See
  [research/subscription-signin-terms.md](research/subscription-signin-terms.md).

## Trying it by hand

Install OpenCode, open it once and sign in or pick a free model, then switch it
on in Settings → Models. Tested with OpenCode 1.19.6 on Linux.
