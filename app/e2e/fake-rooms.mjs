// A stand-in for zWork Cloud's group chat relay (cloud-src/api/src/rooms.rs) for
// the end-to-end tests: just the calls the backend makes, kept in memory. The
// backend's ZWORK_ROOMS_API_BASE points at the fake cloud, which hands
// /api/rooms/* here. A bearer token is a person: "e2e-sam" is Sam, "e2e-kim"
// is Kim, and so on (the word after "e2e-", capitalised).
// POST /__e2e/rooms {"on": false} answers every room call with a bare 404, as
// a cloud without the relay deployed does; "reset": true also empties it and
// drops open streams; "streams": false drops them and refuses new ones (503)
// until "streams": true, as when the connection is lost. GET /__e2e/rooms counts what the backend did: streams
// open now, streams opened, message fetches (polling) per person, and every
// room request it got ("METHOD /path?query body"), to check what reached the relay.
// Message bodies are opaque here: the apps seal them end to end.
// GET /api/rooms/stream?since=<id> pushes each new message as an SSE event,
// after replaying the ones newer than `since`, like the real relay.
import { randomUUID } from "node:crypto";

export function roomsFake() {
  let on = true;
  let rooms = new Map();
  let nextMessage = 1;
  let streams = new Set();
  let opened = 0;
  let streamsOn = true;
  let refused = 0;
  let fetches = {};
  let received = [];
  const push = (res, room, msg) => res.write(`event: message\nid: ${msg.id}\ndata: ${JSON.stringify({ room_id: room.id, message: msg })}\n\n`);
  const person = (req) => {
    const token = (req.headers.authorization || "").replace(/^Bearer\s+/i, "");
    const word = token.match(/^e2e-(\w+)$/)?.[1];
    return word ? { id: `u-${word}`, name: word[0].toUpperCase() + word.slice(1) } : null;
  };
  const view = (room) => ({
    id: room.id,
    title: room.title,
    owner_id: room.owner,
    members: [...room.members.values()].map((m) => ({ user_id: m.id, name: m.name, is_owner: m.id === room.owner })),
    last_message_id: room.messages.at(-1)?.id ?? 0,
  });

  /** Answers a room call, or returns false when the path isn't one. */
  return function handle(req, res, body, send) {
    const url = new URL(req.url, "http://x");
    if (req.method === "POST" && url.pathname === "/__e2e/rooms") {
      const b = JSON.parse(body || "{}");
      on = b.on !== false;
      if (b.streams !== undefined) streamsOn = b.streams;
      if (b.reset || b.streams === false) {
        for (const s of streams) s.res.end();
        streams = new Set();
      }
      if (b.reset) {
        rooms = new Map();
        fetches = {};
        received = [];
        opened = 0;
        refused = 0;
        streamsOn = true;
      }
      send(res, 200, { ok: true, on });
      return true;
    }
    if (req.method === "GET" && url.pathname === "/__e2e/rooms") {
      send(res, 200, { open: streams.size, opened, refused, fetches, received });
      return true;
    }
    const m = url.pathname.match(/^\/api\/rooms(?:\/([^/]+))?(?:\/(\w+))?(?:\/([^/]+))?$/);
    if (!m) return false;
    received.push(`${req.method} ${req.url} ${body || ""}`);
    if (!on) {
      res.writeHead(404);
      res.end();
      return true;
    }
    const me = person(req);
    if (!me) return send(res, 401, { error: "unauthorized" }), true;
    const [, id, part, arg] = m;
    const b = JSON.parse(body || "{}");
    const ok = (key, v) => send(res, 200, { me: me.id, [key]: v });
    if (!id && req.method === "POST") {
      const room = { id: randomUUID(), title: (b.title || "").trim() || "Group chat", owner: me.id, members: new Map([[me.id, me]]), messages: [], invites: new Set() };
      rooms.set(room.id, room);
      return ok("room", view(room)), true;
    }
    if (id === "stream" && !part && req.method === "GET") {
      if (!streamsOn) return refused++, send(res, 503, { error: "unavailable" }), true;
      const since = Number(req.headers["last-event-id"] || url.searchParams.get("since") || 0);
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
      res.write(":ok\n\n");
      const mine = [...rooms.values()].filter((r) => r.members.has(me.id));
      const missed = mine.flatMap((r) => r.messages.filter((x) => x.id > since).map((x) => [r, x])).sort((a, b) => a[1].id - b[1].id);
      for (const [r, x] of missed) push(res, r, x);
      const s = { res, me: me.id };
      streams.add(s);
      opened++;
      res.on("close", () => streams.delete(s));
      return true;
    }
    if (!id && req.method === "GET") return ok("rooms", [...rooms.values()].filter((r) => r.members.has(me.id)).map(view)), true;
    if (id === "join" && req.method === "POST") {
      const code = String(b.code || "").trim().replace(/[#?].*$/, "").replace(/\/+$/, "").split("/").pop();
      const room = [...rooms.values()].find((r) => r.invites.has(code));
      if (!room) return send(res, 410, { error: "invite_expired" }), true;
      room.members.set(me.id, me);
      return ok("room", view(room)), true;
    }
    const room = rooms.get(id);
    if (!room || !room.members.has(me.id)) return send(res, 404, { error: "room_not_found" }), true;
    if (!part && req.method === "GET") return ok("room", view(room)), true;
    if (part === "invites" && req.method === "POST") {
      const code = randomUUID().replace(/-/g, "").slice(0, 12);
      room.invites.add(code);
      return ok("invite", { code, expires_at: new Date(Date.now() + 7 * 86_400_000).toISOString() }), true;
    }
    if (part === "members" && req.method === "DELETE") {
      // Like the cloud: you can leave, only the owner can take someone else out, and the next member takes over.
      const target = arg === "me" ? me.id : arg;
      if (target !== me.id && room.owner !== me.id) return send(res, 403, { error: "not_allowed" }), true;
      if (!room.members.delete(target)) return send(res, 404, { error: "room_not_found" }), true;
      if (room.owner === target) room.owner = room.members.keys().next().value ?? room.owner;
      return ok("ok", true), true;
    }
    if (part === "messages" && req.method === "GET") {
      const after = Number(url.searchParams.get("after") || 0);
      fetches[me.id] = (fetches[me.id] || 0) + 1;
      return ok("messages", room.messages.filter((x) => x.id > after)), true;
    }
    if (part === "messages" && req.method === "POST") {
      let msg = room.messages.find((x) => x.author_id === me.id && x.client_id === b.client_id);
      if (!msg) {
        msg = { id: nextMessage++, author_id: me.id, author_name: me.name, crew_name: b.crew_name ?? null, client_id: b.client_id, body: b.body, created_at: new Date().toISOString() };
        room.messages.push(msg);
        for (const s of streams) if (room.members.has(s.me)) push(s.res, room, msg);
      }
      return ok("message", msg), true;
    }
    send(res, 404, { error: "room_not_found" });
    return true;
  };
}
