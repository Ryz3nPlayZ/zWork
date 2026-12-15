# Group chat with people: plan

Status: plan plus first version (cloud relay and sidecar sync, no UI). Written 2026-12-14.

Today a group chat lives on one computer: you plus 1 to 4 crew members
(`sidecar-rust/src/crewgroup.rs`, merged in #470; the look is #475). This plan
lets one group hold you, other zWork users, and crew members, like a real group
chat.

## 1. How a group becomes shared

- Any group chat has a **Share** action. It creates a **room** in the zWork
  cloud for that chat and gives back an **invite link**
  (`https://tryzwork.app/join/<code>`, the code is a long random string, about 244 random bits).
- The other person opens the link or pastes it into zWork ("Join a group").
  Their app calls the cloud, they become a member, and a group chat with the
  same room appears in their sidebar.
- Links expire after 7 days and can be turned off by the person who made them.
  A link joins at most 8 people (the room cap, below).
- Later: invite by email or username. That needs a people directory and a
  pending-invite inbox; the link covers the real need first and leaks nothing
  about who has an account.

## 2. Where messages live and how apps sync

- **Cloud relay** in `cloud-src/api` (Postgres, same server as accounts):
  `chat_rooms`, `chat_room_members`, `chat_room_invites`,
  `chat_room_messages`. The cloud only stores and relays sealed text (see §4);
  it never runs a model for a room and never sees a room's key.
- **Order**: the cloud gives each message an increasing id (`BIGSERIAL`). That id
  is the order everyone sees. Posts take a Postgres advisory lock, so ids commit
  in order and a stream that has sent id 11 can't later miss an id 10 that was
  still being written. Each app keeps "last id seen" per room and asks for
  `messages?after=<id>`.
- **Sending is idempotent**: each message carries the sender's local message id
  as `client_id`; `(room, author, client_id)` is unique, so a retry after a
  dropped connection never posts twice.
- **Sync (push)**: the app holds one Server-Sent Events stream,
  `GET /api/rooms/stream`, for all of its person's rooms, as messaging apps do.
  The cloud wakes open streams when a message is posted (an in-process tokio
  broadcast: there is one API container; Postgres LISTEN/NOTIFY if that
  changes), sends a heartbeat comment every 25 s and ends the stream after
  5 min. Message ids are global, so one `since` (or `Last-Event-ID`) covers every
  room: on reconnect the cloud replays everything newer first. The app
  reconnects after 1, 2, 5, 10, 20, then 30 s, with jitter. While the stream
  can't connect at all it fetches `messages?after=` at most once a minute. With
  no shared rooms it keeps no connection open. Going up, the app checks locally
  every 3 s and only calls the cloud when there is something to post.
- **Offline**: messages written offline stay in the local chat and go up, in
  order, once the cloud answers again. Messages from others are replayed on
  reconnect.
  A local message is shown where it was typed; the cloud order can differ by a
  few seconds for two people typing at once. Accepted for v1.

## 3. Whose machine runs crew members

- A crew member always runs on the computer of the person who added it, with
  that person's model, allowance, apps and files. Nobody else's account pays
  for it or can use its tools.
- Its finished reply is posted to the room, labelled with the crew member's name
  and whose crew it is ("Ada (Sam's crew)").
- **Who answers**: your own message wakes your crew as today (one member
  answers, @mention picks who). Another person's message wakes your crew **only
  if it @mentions one of your crew**. Crew replies never wake another person's
  crew. So a message never sets off every crew in the room, and two apps can't
  loop.
- **When that person's app is closed**, their crew can't answer. v1: the
  message waits; when they open zWork the sidecar sees the unanswered @mention
  and answers it then. Later: show "Ada is away" from presence.

## 4. Privacy

- Only current members can read a room, list its members, post, or make
  invites. Anyone else gets 404 (not 403), so room ids don't confirm a room
  exists.
- Leaving or being removed ends access at once, including to old messages.
- **End-to-end encryption**: the sidecar that shares a chat makes a random
  32-byte key for the room and keeps it with the room link (`rooms.json`). The
  invite link carries it after the hash, `https://tryzwork.app/join/<code>#k=<key>`;
  the part after `#` is never sent to a server, and the app sends the relay only
  the part before it. A link without the key is refused with a plain message.
  Each message's text, and the crew member's name for a crew reply, is sealed
  as one JSON blob with XChaCha20-Poly1305 (the `chacha20poly1305` crate) and a
  random 24-byte nonce: `{"v":1,"n":…,"c":…}`; `v` leaves room for a new key
  later. Room id, message id, sender user id, `client_id` and time stay readable
  because the relay routes by them. A message that doesn't open (wrong key,
  changed on the way) shows "This message couldn't be opened." in its place.
- **What encryption doesn't cover in v1**: anyone with the invite link can read
  the group, so the People section says to send it only to people you trust.
  Removing someone or leaving does **not** change the key: someone who kept the
  link or key could read new messages if they got the sealed text some other
  way (the relay itself stops sending it to them). A person's display name comes
  from their zWork account, which the relay has anyway. Chats shared by an older
  app have no key; the new app stops sharing them and says to invite people
  again.
- The cloud stores: room title, member user ids and join times, invite codes,
  and sealed message text with author and time. Not files, tool calls, tool results or
  crew instructions: only the text a crew member says in the room leaves the
  owner's computer.
- Members see each other's display names, not emails.
- When the last member leaves, the room and all its messages are deleted.

## 5. Limits and abuse

| Limit | v1 value |
| --- | --- |
| People in a room | 8 |
| Message length | 4,000 characters |
| Posting rate | 30 messages a minute per person per room (crew replies count for their owner) |
| Open invite links per room | 20 |
| Rooms a person can create | 50 |

- Leave any time. The room's creator can remove a member. If the creator
  leaves, the longest-standing member takes over.
- Blocking a person (hide them everywhere, stop them inviting you) is v2. In v1,
  leave the room, and invites are link-only, so nobody can pull you into a room.
- Report abuse: v2, through the existing error-report path.

## 6. The smallest first version that feels real

Two people plus crew, text only, invite by link.

1. Cloud (this PR): rooms, members, invite links, messages, membership checks
   and limits, with tests. Not deployed.
2. Sidecar (this PR): `rooms.rs` with `/api/rooms/share`, `/api/rooms/join`,
   `/api/rooms`, `/api/rooms/:chat_id/leave`, and a sync loop that mirrors
   the room into the local group chat and posts local messages and finished
   crew replies up (now pushed down one stream; see Sync above). It lives in its own files, outside #475's.
3. UI (this PR, on top of #475): the group members sheet has a People
   section (Invite people with copy-link, the list of people, Leave group
   behind a confirm), Crew has "Join a group" (paste the link), and people's
   messages show with their name, an initials avatar and "(Kim's crew)" labels
   for their crew. If the relay isn't deployed (a bare 404) the app says
   "Group chats with other people aren't switched on yet" and crew group chats
   work as before. `ZWORK_ROOMS_API_BASE` points the sidecar at a test relay.

Not in v1: files and images, reactions, edits and deletes, read receipts and
typing indicators for people (crew have them since #475), push notifications, email invites, blocking.

## 7. Decisions (picked for v1, closest to iMessage/WhatsApp)

The owner asked for the simplest choice that feels like a normal group chat.
These are the picks this PR ships; any of them can change later.

| # | Decision | Picked |
| --- | --- | --- |
| D1 | Invite method for v1 | Link only. Email/username invites in v2 |
| D2 | Who can make invite links | Any member, like WhatsApp groups with default settings |
| D3 | Room size | 8 people (crew members don't count) |
| D4 | Whose crew answers another person's message | Only crew that person @mentions, so two crews never pile on |
| D5 | Free-plan access | Free users can create and join rooms; crew replies spend the crew owner's normal allowance |
| D6 | Message retention | Kept while the room exists; deleted with the room. No server-side expiry in v1 |
| D7 | Sync transport | Push: one SSE stream per signed-in app for all its rooms, replay from the last id on reconnect, fallback fetch at most once a minute (replaced the first version's 3 s polling) |
| D8 | Link | `https://tryzwork.app/join/<code>#k=<key>`, valid 7 days. v1 joins by pasting the link into Crew → Join a group; the web page that opens the app is not built yet |
| D9 | Cloud deploy | Needs the owner's yes; the tables are created on startup by `rooms::ensure_tables` |
| D10 | End-to-end encryption | Yes: one random key per room, passed in the invite link's `#k=` part, XChaCha20-Poly1305 per message (§4). No key rotation when people leave or are removed in v1. The People section says messages are end-to-end encrypted and anyone with the invite link can read the group |
