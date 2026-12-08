# Today, on-device mail and notes

Three pieces that work together:

- **Today** is the screen zWork opens on. It shows the day's meetings, with
  the recent mail and past notes for each one; up to five threads that are
  waiting on a reply, each with a drafted answer; and what the scheduled
  tasks did overnight, with the pages and tools they checked.
- **Mail** keeps a read-only copy of the last 90 days of the user's Gmail on
  their computer. zWork signs in to Google itself (not through Composio) and
  syncs every five minutes. The assistant searches and reads this copy with
  `search_mail` and `read_mail`, which are instant and need no network. The
  Mail screen is a plain reader over the same copy.
- **Notes** are Markdown files on the user's computer. A meeting on Today
  opens its own note. The assistant can search, read and add to notes, so
  what was said in a meeting is there the next time that person or topic
  comes up.

Calendar, sending mail and every other app still go through Composio.

## Setting up Google sign-in

zWork needs its own Google OAuth client before the Mail screen can connect.
This is a one-time job for whoever builds zWork, not for each user.

1. **Create a Google Cloud project** at `https://console.cloud.google.com/`.
   Use a project of its own for the mail client, so its consent screen and
   quota aren't shared with anything else.
2. **Turn on the Gmail API:** APIs & Services, then Library, then Gmail API,
   then Enable.
3. **Set up the consent screen** (APIs & Services, then OAuth consent screen,
   or Google Auth Platform on newer consoles):
   - User type: **External**.
   - Publishing status: leave it in **Testing**.
   - App name, support email and developer email: anything sensible, such as
     "zWork".
   - Scopes: add `https://www.googleapis.com/auth/gmail.readonly` and nothing
     else.
   - Test users: add each Google account that will try it.
4. **Make the client:** Credentials, then Create credentials, then OAuth
   client ID, with application type **Desktop app**. Download the JSON file.
5. **Give the client to zWork**, in any one of these ways (the first one
   found wins):
   1. Environment variables when the sidecar starts:
      `ZWORK_GOOGLE_CLIENT_ID` and `ZWORK_GOOGLE_CLIENT_SECRET`.
   2. The downloaded file, saved as `google-oauth-client.json` in zWork's
      state folder (`ZWORK_HOME`: `zWork/state` in the system's local app
      data folder for the desktop app, `~/.zwork` for a bare sidecar). Both
      Google's own format (`{"installed": {...}}`) and a flat
      `{"client_id": ..., "client_secret": ...}` work.
   3. The same two environment variables set **when the sidecar is built**
      (`cargo build`), so a release carries the client. Set them as CI
      secrets for a release build; don't commit them.
6. Restart zWork, open Mail and press **Connect Gmail**. The browser opens
   Google's consent page; after "Allow", the tab says it can be closed and
   the first sync starts.

### What Testing mode means

- Only the test users from step 3 can sign in, up to 100 of them.
- Google expires the sign-in after **7 days**. zWork then shows "Google signed
  zWork out" on Mail and keeps the cached mail; **Sign in again** picks up
  where it left off.
- Google shows an "unverified app" warning on the consent page. Test users
  can go past it.

To let anyone sign in, the app has to be published and verified by Google.
`gmail.readonly` is a restricted scope, so verification includes a yearly
third-party security assessment. That is worth doing only once the feature
has proved itself with test users.

The client secret of a Desktop client isn't a real secret (Google says as
much for installed apps), and the sign-in uses PKCE. It still doesn't belong
in the repo.

## First run: what to check

Go in this order. Each step says what working looks like and what a failure
usually means. The sign-in and the calendar call were only tested against a
fake Google, so steps 2 and 5 are the ones to watch.

1. **Mail knows the client.** Open Mail. "Mail isn't set up in this copy of
   zWork" means the sidecar didn't find the client id: check the file's name
   and folder, or the two variables, then restart zWork.
2. **Sign-in.** Press Connect Gmail. Google's consent page opens; go past the
   "unverified app" warning and allow read access. The tab then says "You're
   signed in". If it doesn't:
   - "Access blocked" or "has not completed the Google verification process"
     on Google's page: that Google account isn't a test user yet.
   - `redirect_uri_mismatch` on Google's page: the client isn't a Desktop
     app client. A Web client won't work.
   - "Google refused the sign-in (…, invalid_client)" in zWork: the client
     secret is missing or doesn't match the client id.
   - "Read access to Gmail wasn't granted": the Gmail box was unticked on
     the consent page. Connect again and leave it ticked.
3. **First sync.** Mail's subtitle shows the message count and "synced just
   now". A big mailbox takes a few minutes (it stops at 5,000 messages). A
   banner saying the Gmail API is turned off means setup step 2 was skipped.
4. **The assistant reads the copy.** In a new chat, ask about an email from
   last week. Its steps should say "Searched your mail for …" rather than a
   Gmail app call.
5. **Today's meetings.** With Google Calendar connected in Connectors, today's
   meetings show under Meetings, each with recent mail from its attendees. If
   the section stays empty on a day with meetings, that's the calendar call:
   send the log lines below.
6. **Waiting on you.** Threads show once something qualifies, and drafts
   appear after the next sync when the Composio Gmail connection is there.
   Approve and send sends a real email, so try it first on a mail you sent
   yourself from another account.
7. **Notes.** Take notes on a meeting, then ask the assistant about that
   meeting in a new chat. It should find the note.

**What to send back when a step fails:** the step's number, the exact words
on the banner or on Google's page, and the lines in `backend.log` (Settings,
Open log folder) that start with `mail:`, `mail sync:` or `today:`. Those
lines hold counts, error text and, for the calendar, only the names of the
fields Composio answered with, never mail or event content.

## Sending replies

The cache is read-only. A drafted reply goes into the Inbox as an approval,
exactly like any other action that needs a yes, and nothing is sent until the
user presses **Approve and send** on Today, in Mail or in the Inbox. The send
itself uses the Composio Gmail connection (`GMAIL_REPLY_TO_THREAD`), so:

- the user has to connect Gmail in Connectors as well, and
- it must be **the same Gmail account** as the one the Mail screen signed in
  to, or the thread ids won't match and the reply fails.

Without the Composio Gmail connection, Today still shows the threads and can
still draft by hand; the send button stays off and a link points to
Connectors.

## How the mail copy works

- **Where:** `ZWORK_HOME/mail/cache.sqlite` (SQLite with a full-text index),
  and `ZWORK_HOME/mail/account.json` for the signed-in address. The Google
  refresh token is in `secrets.json` with zWork's other keys, under
  `google_mail_refresh_token`.
- **What:** messages from the last 90 days (at most 5,000), without drafts,
  spam or trash. Each keeps its sender, recipients, subject, labels, date and
  plain-text body (HTML mail is converted to text, capped at 20,000
  characters). Attachments are not downloaded.
- **When:** 20 seconds after zWork starts, then every five minutes
  (`ZWORK_MAIL_SYNC_SECS` changes that, 30 seconds at least). The first sync
  lists the last 90 days and fetches four messages at a time; later syncs ask
  Gmail only for what changed since the last one. If Gmail says the change
  history is too old, zWork lists again and fetches only what it doesn't
  have.
- **Clear cached mail** (Mail, the menu next to Sync now) deletes the file
  and pauses syncing until **Sync now**.
- **Disconnect Gmail** revokes zWork's Google sign-in, deletes the token and
  the cache.
- Signing in to a different Google account clears the old account's copy
  first.

## Today

- **Meetings** come from Google Calendar through Composio
  (`GOOGLECALENDAR_EVENTS_LIST`, falling back to `GOOGLECALENDAR_FIND_EVENT`),
  cached for five minutes, plus zWork's own calendar events. Each shows its
  join link, the last 30 days of mail with its attendees (or mail about its
  title), and notes from earlier meetings with the same name or people.
  **Prep me** writes a short brief from that mail and those notes into the
  meeting's note. **Take notes** opens the meeting's note.
- **Waiting on you** picks threads from the last 14 days whose newest message
  is from someone else, is still in the inbox, isn't a newsletter or a
  robot, and was sent to the user directly or is in a conversation they've
  written in. A question, a known sender and Gmail's Important label rank a
  thread higher. Up to five show; **Dismiss** hides one.
- **Drafts:** after each sync, zWork drafts replies for new waiting threads,
  up to five a day, only when the Composio Gmail connection is there. Each
  draft is one short model call on the user's plan. Today's Preferences has
  a switch to turn this off; **Draft a reply** still works by hand.
- **Overnight** lists scheduled tasks that ran since 6 PM yesterday (or since
  6 AM, after 6 PM), with their result, their summary and the pages and
  tools each one checked, read from the run's own trace.
- **Open zWork on Today** (Preferences on Today) switches the start screen
  back to a new chat. The web and demo builds always start on a chat.

## Notes

- **Where:** `ZWORK_HOME/notes/<id>.md`, a JSON header between `---` lines
  (title, dates, the meeting it belongs to, tags) and the Markdown body.
- One note per meeting: Take notes and Prep me on the same meeting open the
  same note.
- The assistant gets `search_notes`, `read_note` and `save_note`. `save_note`
  adds to an existing note or makes a new one; it never overwrites what's
  there.

## Endpoints

All on the local sidecar, behind the usual `x-zwork-token` header.

| Method and path | What it does |
|---|---|
| `GET /api/mail/status` | Whether a client is configured, the account, sync state and message count |
| `POST /api/mail/connect` | Starts Google sign-in; returns the consent URL to open |
| `POST /api/mail/sync` | Syncs now (and unpauses after a clear) |
| `POST /api/mail/clear` | Deletes the cache and pauses syncing |
| `POST /api/mail/disconnect` | Revokes the sign-in and deletes the token and cache |
| `GET /api/mail/messages?folder=&q=&limit=&before_ms=` | One row per thread, newest first |
| `GET /api/mail/threads/:thread_id` | A thread's messages, oldest first, with any waiting draft |
| `GET /api/today?refresh=1` | Everything on Today; `refresh` skips the calendar cache |
| `PUT /api/today/settings` | `{ "auto_draft": bool }` |
| `POST /api/today/waiting/:thread_id/draft` | Drafts a reply and files it as an Inbox approval |
| `POST /api/today/waiting/:thread_id/dismiss` | Hides a thread from Waiting on you |
| `PATCH /api/today/drafts/:item_id` | `{ "body": "..." }` edits a draft before approval |
| `POST /api/today/prep` | `{ "meeting": {...} }` writes a prep brief into the meeting's note |
| `GET, POST /api/notes` | Lists (`?q=` searches) or makes a note |
| `GET, PUT, DELETE /api/notes/:note_id` | Reads, edits or deletes one |

Sending a draft is the existing `POST /api/inbox/:id/approve`.

## Testing without Google

`sidecar-rust/src/mail/tests.rs` runs the whole flow against a fake Google
server: sign-in through the loopback page with PKCE, the first sync, a change
sync with a new, a relabelled and a deleted message, the two agent tools,
clear and disconnect. These variables point the sidecar at such a server:
`ZWORK_GOOGLE_AUTH_URL`, `ZWORK_GOOGLE_TOKEN_URL`, `ZWORK_GOOGLE_REVOKE_URL`
and `ZWORK_GMAIL_API_BASE`.

## Not done yet

- The Calendar call's parameter names follow Composio's published schema but
  haven't been run against a real calendar.
- Attachments aren't cached, and mail older than 90 days needs the Composio
  Gmail tools.
- Replies go out through Composio rather than the on-device sign-in, because
  the on-device client only asks to read.
