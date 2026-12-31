#!/usr/bin/env python3
"""Run the native (GPUI) app on Linux with no display, and take screenshots.

    apt-get install -y xvfb openbox xdotool imagemagick mesa-vulkan-drivers \
        libxkbcommon-x11-dev libwayland-dev libasound2-dev
    cd zwork-rs && cargo build -p zwork-app -p rwork-backend
    python3 scripts/gpui-shots.py OUT_DIR                 # walk every screen
    python3 scripts/gpui-shots.py OUT_DIR --size 860x560  # the smallest window
    python3 scripts/gpui-shots.py OUT_DIR --dark --only home,chat
    python3 scripts/gpui-shots.py OUT_DIR --empty --only home,notes  # what a new person sees
    python3 scripts/gpui-shots.py OUT_DIR --serve         # start it, then drive it
                                                          # yourself with xdotool

Xvfb is the screen and Mesa's lavapipe draws on it (Vulkan in software). The app
gets a throwaway home folder with made-up data, a random port (never 8787), a
model server in this script that streams fixed answers, and made-up market data.
Everything else on the network goes to a dead proxy, so no real account or
service is touched. It clicks fixed places in the window: if the sidebar or the
Settings list changes, update NAV and SETTINGS below, and look at every picture.
"""
import argparse
import base64
import json
import math
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid
import zlib
from datetime import date, datetime, timedelta
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent  # zwork-rs/
TOKEN = "gpui-shots"
LONG_TITLE = "Compare the three venue quotes for the regional planning offsite and draft a reply to each"

REPLY = """Here is where the budget stands after this week's invoices.

## What changed

- Catering came in **$420 under** the estimate because two people dropped out
- The venue added a cleaning fee that wasn't in the first quote, so check it before you sign
- Travel is unchanged

| Item | Planned | Actual |
| --- | --- | --- |
| Venue | $3,200 | $3,450 |
| Catering | $1,900 | $1,480 |
| Travel | $2,100 | $2,100 |

You are still **$170 under** the total. Want me to write to the venue about the cleaning fee?"""


def free_port():
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        if port != 8787:
            return port


def serve(handler, port):
    server = ThreadingHTTPServer(("127.0.0.1", port), handler)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()


# --- The stand-in model ------------------------------------------------------


def answer(text):
    if "MEMORY NOTES START" in text:
        return '<skip_summary reason="noise" />'
    if "launch" in text.lower():
        return "Friday works. I'll have the page copy ready by Thursday noon, so there's time for one round of changes."
    if "budget" in text:
        return REPLY
    return "Done. I checked it against your notes and nothing is missing."


def hotel_picture():
    """A plain two-tone PNG, so a shot shows whether a page's own picture was loaded."""
    w, h = 320, 240
    rows = b"".join(b"\0" + b"".join(bytes((92, 110, 104) if y > h * 0.62 - abs(x - w / 2) / 4 else (196, 206, 205)) for x in range(w)) for y in range(h))
    part = lambda kind, data: len(data).to_bytes(4, "big") + kind + data + zlib.crc32(kind + data).to_bytes(4, "big")
    head = w.to_bytes(4, "big") + h.to_bytes(4, "big") + bytes((8, 2, 0, 0, 0))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", head) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b"")


def hotels(site):
    """A row of picture cards: one page shares a picture, one doesn't, one was never read, one has no page."""
    cards = [
        {"title": "The Middle House", "url": f"{site}/hotels/middle", "meta": "Jing'an, 4.7 stars, $310", "text": "Quiet rooms above the shops, with a large pool.", "tags": ["Pool", "Metro 3 min"]},
        {"title": "Bund Riverside", "url": f"{site}/hotels/bund", "meta": "The Bund, 4.4 stars, $180", "text": "River views for less, but the rooms facing the street are loud until late, breakfast is served in the building next door, and the lift stops at the ninth floor."},
        {"title": "A hotel with a long name that has to wrap onto a second line and then stop", "url": f"{site}/hotels/unread", "meta": "Xuhui, 4.5 stars, $205", "tags": ["Breakfast included", "Gym", "Late check-out"]},
        {"title": "Lane 88", "meta": "Huangpu, 4.6 stars, $160", "text": "Ask by phone; it has no website."},
    ]
    lines = "\n".join(json.dumps({"type": "card", **c}) for c in cards)
    return f"Four modern hotels, all close to the centre:\n\n```ui\n{lines}\n```\n\nShall I check dates for one of them?"


class Model(BaseHTTPRequestHandler):
    asked = []  # every message list, to see what the model was told
    calls = []  # the last user message of every request about the quiet service

    def log_message(self, *_):
        pass

    def do_GET(self):
        """The hotel pages behind the picture cards."""
        name = self.path.removeprefix("/hotels/")
        self.send_response(200 if self.path.startswith("/hotels/") else 404)
        self.send_header("content-type", "image/png" if name.endswith(".png") else "text/html")
        self.end_headers()
        share = '<meta property="og:image" content="/hotels/middle.png">' if name == "middle" else ""
        self.wfile.write(hotel_picture() if name == "middle.png" else f"<html><head>{share}</head><body><h1>{name}</h1><p>{'A quiet hotel close to the metro. ' * 9}</p></body></html>".encode())

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["content-length"])))
        msgs = req.get("messages", [])
        Model.asked.append(json.dumps(msgs, ensure_ascii=False))
        users = [m["content"] for m in msgs if m["role"] == "user"]
        last = users[-1] if users else ""
        last = last if isinstance(last, str) else " ".join(p.get("text", "") for p in last)
        base = {"id": "x", "object": "chat.completion.chunk", "created": 0, "model": req.get("model")}
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        if any("go quiet" in str(u) for u in users) and "stream" in req and req["stream"]:
            Model.calls.append(last)
            if len(Model.calls) == 1:
                # Half a reply, then nothing, with the connection still open.
                half = "Good, this is a well-documented story with real numbers. Let me pull one of the deal trackers for a solid set of figures before drawing"
                chunk = {**base, "choices": [{"index": 0, "delta": {"role": "assistant", "content": half}, "finish_reason": None}]}
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
                self.wfile.flush()
                time.sleep(600)
                return
        if "trip summary" in last and req.get("stream"):
            # A reply that arrives piece by piece: markdown, a ```ui block, then a ```chart.
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.end_headers()
            for piece in LIVE:
                chunk = {**base, "choices": [{"index": 0, "delta": {"role": "assistant", "content": piece}, "finish_reason": None}]}
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
                self.wfile.flush()
                time.sleep(1.5)
            self.wfile.write(f"data: {json.dumps({**base, 'choices': [{'index': 0, 'delta': {}, 'finish_reason': 'stop'}]})}\n\n".encode())
            return self.wfile.write(b"data: [DONE]\n\n")
        read = 0  # pages read since the question
        while read < len(msgs) and msgs[-1 - read]["role"] == "tool":
            read += 1
        site = f"http://127.0.0.1:{self.server.server_port}"
        if "hotels" in last and read == 0 and req.get("tools"):
            calls = [{"index": i, "id": f"call_h{i}", "type": "function", "function": {"name": "web_fetch", "arguments": json.dumps({"url": f"{site}/hotels/{n}"})}} for i, n in enumerate(("middle", "bund"))]
            steps = (({"role": "assistant", "tool_calls": calls}, None), ({}, "tool_calls"))
        elif "hotels" in last:
            steps = (({"role": "assistant", "content": hotels(site)}, None), ({}, "stop"))
        elif "packing list file" in last and msgs and msgs[-1]["role"] != "tool":
            # A tool call, so the run shows a tool row and (when asked first) an approval.
            call = {"index": 0, "id": "call_1", "type": "function",
                    "function": {"name": "write", "arguments": json.dumps({"path": "packing-list.md", "content": "- Badges\n- Adapters\n"})}}
            steps = (({"role": "assistant", "tool_calls": [call]}, None), ({}, "tool_calls"))
        else:
            if "slowly" in last and msgs and msgs[-1]["role"] == "tool":
                time.sleep(6)  # time to see the step before the answer
            text = ARTIFACTS if "money loop" in last else "Saved it as packing-list.md." if msgs and msgs[-1]["role"] == "tool" else answer(last)
            steps = (({"role": "assistant", "content": text}, None), ({}, "stop"))
        for delta, end in steps:
            chunk = {**base, "choices": [{"index": 0, "delta": delta, "finish_reason": end}]}
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


LIVE = [
    "Here's **where the trip stands**:\n\n- Flights booked\n- Hotel on hold\n\n```ui\n",
    '{"type":"card","title":"Hotel","text":"Holding the room until Friday"}\n',
    '{"type":"stat","label":"Nights","value":3}\n{"type":"stat","label":"Total","value":"$540"}\n```\n\n```chart\n',
    '{"type":"bar","x":"day","series":["cost"],"data":[{"day":"Fri","cost":180},{"day":"Sat","cost":200},{"day":"Sun","cost":160}]}\n```\n\nShould I confirm the hotel?',
]


# A diagram with many connections and a small web page, as the model writes them.
MONEY = """flowchart LR
  NV[Nvidia] -->|"invests up to $100B"| OA[OpenAI]
  NV -->|"invests up to $10B"| AN[Anthropic]
  NV -->|"$2B stake"| CW[CoreWeave]
  NV -->|"$2B stake"| NB[Nebius]
  NV -->|"up to $2B"| XA[xAI]
  NV -->|"guarantees leases"| OA
  NV -->|"$36B capacity deal"| CW
  AMD[AMD] -->|"warrants for 10%"| OA
  AMD -->|"up to $5B"| AN
  BC[Broadcom] -->|"backstops leases"| AN
  BC -->|"lends A/R"| AN
  MS[Microsoft] -->|"owns 27%"| OA
  MS -->|"invests $5B"| AN
  AZ[Amazon] -->|"invests $38B"| OA
  AZ -->|"invests $8B"| AN
  GO[Google] -->|"invests $3B"| AN
  OA -->|"$250B Azure"| MS
  OA -->|"~$300B compute"| OR[Oracle]
  OA -->|"$138B AWS"| AZ
  OA -->|"$22.4B compute"| CW
  AN -->|"$30B Azure"| MS
  AN -->|"TPU deal"| GO
  AN -->|"AWS Trainium"| AZ
  OR -->|"buys GPUs"| NV
"""
PAGE = """<!DOCTYPE html><html><head><style>
body{font:14px/1.5 system-ui;padding:24px}h1{font-size:22px;margin:0 0 4px}p{color:var(--zwork-ink-muted);margin:0 0 16px}
.row{display:grid;grid-template-columns:repeat(3,1fr);gap:12px;margin-bottom:20px}.tile{background:var(--zwork-surface);border-radius:12px;padding:14px}
.tile b{display:block;font-size:20px}.bar{height:14px;border-radius:7px;background:var(--zwork-chart-1);margin:4px 0 14px;animation:grow 1s both}@keyframes grow{from{width:0}}
</style></head><body><h1>The big tech money loop</h1><p>How chipmakers, clouds and AI labs fund each other.</p>
<div class="row"><div class="tile"><b>$1.6T</b>compute promised</div><div class="tile"><b>$110B</b>revenue a year</div><div class="tile"><b>$118B</b>guarantees</div></div>
<div id="bars"></div><script>for(const [n,v] of [["OpenAI",96],["Anthropic",74],["Microsoft",61],["Amazon",52],["Google",40],["CoreWeave",33],["Oracle",30],["Nebius",12]])bars.innerHTML+=`${n}<div class="bar" style="width:${v}%"></div>`;</script>
<p>Last line of the page.</p></body></html>"""
ARTIFACTS = f"""Here is every deal in one map:

[[DOCUMENT kind="diagram" title="The AI money loop" language="mermaid"]]
{MONEY}[[/DOCUMENT]]

And a page with the totals:

[[DOCUMENT kind="preview" title="The big tech money loop" language="html"]]
{PAGE}
[[/DOCUMENT]]

Nvidia pays into almost everyone, and most of it comes back as orders."""


# --- Made-up market data, in front of the real backend -----------------------

STOCKS = [
    ("NWND", "Northwind Traders", "Consumer Staples", 142.31, 1.84, 310e9),
    ("CNTS", "Contoso", "Information Technology", 418.07, -0.62, 2.1e12),
    ("FABR", "Fabrikam Industries", "Industrials", 88.4, 0.35, 95e9),
    ("ADVW", "Adventure Works International Holdings", "Consumer Discretionary", 61.92, -2.71, 44e9),
    ("WIDE", "Wide World Importers", "Health Care", 233.1, 0.0, 180e9),
    ("TAIL", "Tailspin Toys", "Communication Services", 19.55, 6.2, 12e9),
    ("LITW", "Litware", "Financials", 171.8, -1.12, 260e9),
    ("PROS", "Proseware", "Energy", 104.6, 2.4, 130e9),
]


def quote(sym):
    known = {s[0]: s for s in STOCKS}
    _, name, _, price, pct, _ = known.get(sym, (sym, sym.strip("^"), "", 5120.4, 0.42, 0))
    prev = price / (1 + pct / 100)
    return {"symbol": sym, "name": name, "currency": "USD", "price": price, "previousClose": prev,
            "change": price - prev, "changePct": pct, "dayHigh": price * 1.01, "dayLow": price * 0.98,
            "yearHigh": price * 1.3, "yearLow": price * 0.7, "volume": 18_400_000, "exchange": "NYSE",
            "type": "INDEX" if sym.startswith("^") else "EQUITY", "marketTime": int(time.time()),
            "points": [prev + (price - prev) * i / 26 + price * 0.004 * math.sin(i) for i in range(27)]}


def market(path):
    """The answer to a /api/finance call that needs the internet, or None to ask the backend."""
    url = urllib.request.urlparse(path)
    q = dict(urllib.parse.parse_qsl(url.query))
    now = int(time.time())
    what = url.path.removeprefix("/api/finance/")
    if what == "quotes":
        return [quote(s) for s in q.get("symbols", "").split(",") if s]
    if what == "chart":
        d = quote(q["symbol"])
        d["range"] = q.get("range")
        d["points"] = [{"t": now - (60 - i) * 86400, "o": c * 0.995, "h": c * 1.01, "l": c * 0.98, "c": c, "v": 1.5e7 + 4e6 * math.sin(i)}
                       for i in range(60) for c in [d["price"] * (0.9 + i / 600 + 0.02 * math.sin(i / 4))]]
        return d
    if what == "news":
        return [{"title": t, "url": "https://example.com/", "source": s, "published": now - h * 3600} for t, s, h in (
            ("Northwind raises its outlook after a strong holiday quarter", "Example Wire", 1),
            ("Why grocery margins are holding up better than anyone expected, and which chains could be next to raise prices", "Example Business Daily", 5),
            ("Contoso slips as investors weigh spending plans", "Example Times", 22))]
    if what == "universe":
        rows = [{"symbol": s, "name": n, "sector": sec, "industry": "Example", "price": p, "changePct": c, "marketCap": cap,
                 "pe": 21.4, "revenueGrowth": 8.1, "netMargin": 12.5, "dividendYield": 1.9, "change1m": c * 2, "changeYtd": c * 5}
                for s, n, sec, p, c, cap in STOCKS]
        return {"asOf": now, "complete": True, "fiscalYear": date.today().year - 1, "rows": rows}
    if what == "calendar":
        day = date.today().isoformat()
        return {"earnings": [{"date": day, "symbol": s[0], "name": s[1], "time": "after close", "estimate": 1.42, "eps": None, "surprisePct": None, "marketCap": s[5]} for s in STOCKS[:4]],
                "economy": [{"date": day, "time": "08:30", "event": "Initial jobless claims", "actual": "", "consensus": "225K", "previous": "219K"}]}
    return None


ANN = {"user_id": "ann", "email": "ann@example.com", "name": "Ann Lee", "tier": "pro"}  # who is signed in for `delete-account`


def front(real_port):
    """Answers market data itself and passes every other call to the backend."""

    class Front(BaseHTTPRequestHandler):
        tried = False

        def log_message(self, *_):
            pass

        def forward(self):
            fake = market(self.path) if self.command == "GET" and self.path.startswith("/api/finance/") else None
            if fake is not None:
                self.send_response(200)
                self.send_header("content-type", "application/json")
                self.end_headers()
                return self.wfile.write(json.dumps(fake).encode())
            body = self.rfile.read(int(self.headers.get("content-length") or 0)) or None
            if self.path == "/api/pilot/run" and b"send" in (body or b"").lower():
                return self.fake_pilot(body)
            if self.path == "/api/chat/stream" and (b"over my limit" in (body or b"") or b"no model yet" in (body or b"")):
                return self.fake_stop(body)
            if self.path in ("/api/session", "/api/account/delete", "/api/desktop/auth/logout"):
                return self.fake_account()
            if self.path in ("/api/logs/send", "/api/replies/report"):
                return self.fake_report(body)
            headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection", "content-length")}
            req = urllib.request.Request(f"http://127.0.0.1:{real_port}{self.path}", body, headers, method=self.command)
            try:
                res = OPENER.open(req)
            except urllib.error.HTTPError as e:
                res = e
            except OSError:
                return  # not up yet: the app sees a dropped connection and retries
            self.send_response(res.status)
            self.send_header("content-type", res.headers.get("content-type") or "application/octet-stream")
            self.end_headers()
            try:
                while data := res.read1(65536):
                    self.wfile.write(data)
                    self.wfile.flush()
            except OSError:
                pass

        def fake_account(self):
            """Our server, for `delete-account`: the first try fails, the second works."""
            deleting = self.path == "/api/account/delete"
            refused = deleting and not Front.tried
            Front.tried = Front.tried or deleting
            self.send_response(502 if refused else 200)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(ANN if self.path == "/api/session" else {}).encode())

        def fake_report(self, body):
            """Reports must not leave this box. A note with "offline" in it is refused."""
            ok = b"offline" not in body and ("reply" in json.loads(body)) == (self.path == "/api/replies/report")
            self.send_response(200 if ok else 502)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({"code": "ZW-DEMO22"} if ok else {"error": "zWork couldn't take it right now. Try again later."}).encode())

        def fake_pilot(self, body):
            """A made-up quick-control run (this box has no desktop driver): a place to click, then a question."""
            act = json.loads(body).get("mode") == "act"
            send = {"x": 760, "y": 560, "w": 64, "h": 28}
            events = [{"type": "read", "app": "Mail", "window": "New message"}]
            if act:
                events += [{"type": "step", "action": "Type the reply"}, {"type": "result", "ok": True, "action": "Type the reply"},
                           {"type": "ask", "id": "demo", "action": "Press Send", "reason": "it sends the email", "frame": send}]
            else:
                events += [{"type": "point", "label": "Send", "frame": send}, {"type": "say", "text": "Send is at the top left of the message."},
                           {"type": "done", "text": ""}, {"type": "end"}]
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.end_headers()
            for e in events:
                self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
                self.wfile.flush()
                time.sleep(0.3)
            if act:
                time.sleep(20)  # the question waits; Stop or the 1.5 s stop timer ends it in the app

        def fake_stop(self, body):
            """A send the backend turns away before it runs: the spend limit, or no model set up."""
            if b"over my limit" in body:
                events = [{"type": "spend_limit", "text": "You've reached your $20.00 monthly limit for your own keys. Raise it in Usage to keep chatting."}]
            else:
                events = [{"type": "needs_setup", "message": "No model credentials are configured. Add an API key in Settings to start chatting."}, {"type": "done"}]
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.end_headers()
            for e in events + [{"type": "end"}]:
                self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
                self.wfile.flush()

        do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = forward

    return Front


# --- Made-up data ------------------------------------------------------------

OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def call(port, method, path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", None if body is None else json.dumps(body).encode(),
                                 {"x-zwork-token": TOKEN, "content-type": "application/json"}, method=method)
    with OPENER.open(req, timeout=60) as r:
        raw = r.read()
    try:
        out = json.loads(raw or b"null")
    except ValueError:
        return raw.decode()  # a streamed reply
    if isinstance(out, dict) and out.get("error"):
        sys.exit(f"seeding failed: {method} {path}: {out['error']}")
    return out


def wait_healthy(port, seconds=60):
    for _ in range(seconds * 4):
        try:
            return call(port, "GET", "/api/health")
        except OSError:
            time.sleep(0.25)
    sys.exit("the backend didn't start")


def seed(port, home):
    def post(path, body):
        return call(port, "POST", path, body)

    project = post("/api/projects", {"name": "Spring offsite", "description": "Venue, travel and agenda for the regional planning offsite in April."})
    pid = project.get("id") or project["project"]["id"]
    post(f"/api/projects/{pid}/files", {"files": [
        {"name": n, "text_content": t, "data_url": "data:text/plain;base64," + base64.b64encode(t.encode()).decode()} for n, t in (
            ("Agenda draft.md", "# Agenda\n\nDay one: planning.\n"),
            ("Venue quotes with cleaning fees and cancellation terms, final version (2).csv", "Venue,Price\nHarbour Hall,3450\n"),
            ("Travel bookings.txt", "Two trains, one flight.\n"))]})
    call(port, "PUT", f"/api/projects/{pid}/context", {"content": "Keep the total under $8,000. Dana signs off on anything above $500."})
    post("/api/projects", {"name": "Home renovation"})

    crew = [post("/api/crew", {"name": n, "color": c, "avatar": a, "instructions": i}) for n, a, c, i in (
        ("Maxine", "clover", "#d97757", "Runs operations. Keeps an eye on budgets, suppliers and deadlines."),
        ("Orla", "drop", "#2a9d8f", "Writes clear, friendly copy and tidies up meeting notes."),
        ("Bartholomew Featherstonehaugh", "mech", "#3a6ea5", "Checks numbers twice. Explains what changed since last week, and says so when something in a report doesn't add up."))]
    crew = [c.get("member", c)["id"] for c in crew]

    files = [{"name": n, "path": f"/tmp/{n}", "mime": "text/plain", "kind": "file", "size": z} for n, z in (
        ("Restaurants near the office with prices and opening hours, final version (2).csv", 48213), ("Menu.pdf", 912), ("Guests", 3400000))]
    for title, text, extra in (
            ("Birthday ideas for Sam", "Ideas for a birthday dinner?", {"attachments": files}),
            ("Weekly numbers", "Summarise the weekly numbers", {}),
            ("Money map", "Show me the money loop", {}),
            ("Lisbon flights in May", "Find a morning flight to Lisbon", {}),
            ("Rewrite the welcome email", "Make this email warmer", {}),
            ("Agenda for day one", "Draft an agenda", {"project_id": pid}),
            ("Invoice reminder to the printing company about the overdue brochures", "Write a polite reminder", {}),
            (LONG_TITLE, "Where does the offsite budget stand after this week's invoices?", {})):
        chat = post("/api/chats", {"title": title, "model": "test", **extra})
        post("/api/chat/stream", {"chat_id": chat["id"], "message": text, "model": "test", **extra})
    # Earlier versions for the Versions menu: ask again, then rewind before it (an edited message parks the rest).
    for text in ("Shorter, please", "Now as a table", "Add last month too"):
        post("/api/chat/stream", {"chat_id": chat["id"], "message": text, "model": "test"})
        last = [m for m in call(port, "GET", f"/api/chats/{chat['id']}")["messages"] if m["role"] == "user"][-1]
        post(f"/api/chats/{chat['id']}/messages/{last['id']}/rewind", {})
    post("/api/chat/stream", {"chat_id": chat["id"], "message": "Yes, write to the venue. Keep it short.", "model": "test"})

    group = post("/api/chats", {"title": "Launch week", "crew_ids": crew, "model": "test"})["id"]
    # The last one makes Orla use a tool, so a member's reply shows its steps above the bubble.
    for text in ("Can we move the launch to Friday?", "@Orla is the launch page ready?", "@Orla save the packing list file too"):
        post(f"/api/chats/{group}/group/send", {"message": text, "model": "test"})
        for _ in range(120):
            if not call(port, "GET", f"/api/chats/{group}").get("group_busy"):
                break
            time.sleep(0.5)

    for title, body, kind in (
            ("Dana runs the Lisbon office", "Dana Reyes, operations lead. Prefers a call to a long email.", "person"),
            ("Write dates day first", "Use 14 April, not April 14.", "preference"),
            ("The offsite budget is $8,000 and Dana signs off on any single cost above $500 before it is booked", "Agreed in March.", "fact")):
        post("/api/memory", {"title": title, "body": body, "kind": kind})

    today = date.today()
    post("/api/events", {"title": "Design review", "date": today.isoformat(), "start_time": "14:00", "end_time": "14:45"})
    # The rest of a busy week: three things at once, a long name, all day, and past midnight.
    monday = today - timedelta(today.weekday())
    for title, day, start, end in (("Regional planning call with the Lisbon, Porto and Madrid offices", 1, "14:00", "15:00"),
                                   ("Interview: designer", 1, "14:00", "14:45"), ("1:1 with Sam", 1, "14:30", "15:00"),
                                   ("Team offsite", 3, None, None), ("Launch party", 3, "22:00", "01:30")):
        post("/api/events", {"title": title, "date": (monday + timedelta(day)).isoformat(), "start_time": start, "end_time": end})
    post("/api/events", {"title": "Dentist", "date": (today + timedelta(1)).isoformat(), "start_time": "10:00", "end_time": "10:30"})
    post("/api/tasks", {"title": "Send the signed venue contract back", "due_date": today.isoformat()})
    post("/api/schedules", {"title": "Morning summary", "prompt": "Summarise what needs me today", "daily_time": "08:30"})
    post("/api/schedules", {"title": "Check the support inbox", "prompt": "Sort new support mail", "interval_minutes": 120})
    post("/api/notes", {"title": "Offsite packing list", "body": "- Badges\n- Adapters\n"})
    call(port, "PUT", "/api/finance/watchlist", {"watchlist": ["NWND", "CNTS", "ADVW"]})
    call(port, "PUT", "/api/finance/portfolio", {"holdings": [{"symbol": "NWND", "shares": 40, "cost": 120.5}, {"symbol": "ADVW", "shares": 12.5, "cost": 70}]})

    for minutes in (32, 7):
        mid = post("/api/meetings/start", {})
        mid = mid.get("id") or mid["meeting"]["id"]
        # Half a second of silence; the backend's fake transcript stands in for speech.
        OPENER.open(urllib.request.Request(f"http://127.0.0.1:{port}/api/meetings/{mid}/audio", b"\0" * 16000, {"x-zwork-token": TOKEN}, method="POST")).read()
        post(f"/api/meetings/{mid}/stop", {})
        time.sleep(1)

    # Widgets are only ever saved by the assistant's own tool, so write them where it does.
    (home / "widgets").mkdir(exist_ok=True)
    now = int(time.time() * 1000)
    for title, ui in (
            ("Reading list for the quarterly planning offsite with the whole regional team",
             'root = Stack([kpis, books])\nkpis = Stack([Metric("Pages read", "1,240", "+8%"), Metric("Books left", "3", "-1")], "row")\n'
             'books = List([Item("Thinking in Systems", "Donella Meadows", "Done"), Item("An unusually long book title that keeps going well past the edge of a small card", "Somebody with a long name too", "Next")])'),
            ("Steps this month", 'root = Stack([chart])\nchart = BarChart(["Oct", "Nov", "Dec"], [Series("Steps", [380, 420, 440]), Series("Goal", [400, 400, 400])])'),
            ("Offsite budget", 'root = Stack([head, line, table, sep, bars, note, actions])\nhead = Header("Planned against spent", "Updated after this week\'s invoices")\n'
             'line = LineChart(["Mon", "Tue", "Wed", "Thu", "Fri"], [Series("Spent", [200, 640, 1100, 1480, 2010]), Series("Planned", [400, 800, 1200, 1600, 2000])])\n'
             'table = Table(["Item", "Planned", "Spent"], [["Venue", "$3,200", "$3,450"], ["Catering", "$1,900", "$1,480"], ["Travel", "$2,100", "$2,100"]])\nsep = Separator()\n'
             'bars = Stack([Progress("Budget used", 7030, 7200), Progress("Tasks done"), Tag("On track")], "row")\nnote = Text("The venue added a cleaning fee.", "muted")\n'
             'actions = Buttons([Button("Write to the venue", @ToAssistant("Write to the venue about the cleaning fee")), Button("Open the quote", @OpenUrl("https://example.com/quote"))])'),
            ("Nothing here yet", 'root = Mystery(1)')):
        wid = uuid.uuid4().hex
        (home / "widgets" / f"{wid}.json").write_text(json.dumps(
            {"id": wid, "title": title, "html": "", "ui": ui, "state": None, "created_at": now, "updated_at": now}))


# --- The app on a virtual screen ---------------------------------------------


class Stage:
    def __init__(self, args):
        self.args, self.procs = args, []
        self.tmp = Path(tempfile.mkdtemp(prefix="gpui-shots-"))
        self.size = tuple(map(int, args.size.split("x")))
        target = Path(args.bin).resolve() if args.bin else ROOT / "target" / "debug"
        self.app, self.backend = target / "zwork", target / "rwork-backend"
        for tool in ("Xvfb", "openbox", "xdotool", "import"):
            if not shutil.which(tool):
                sys.exit(f"{tool} is missing: see the apt-get line at the top of this file")
        for f in (self.app, self.backend):
            if not f.is_file():
                sys.exit(f"{f} is missing: cargo build -p zwork-app -p rwork-backend")

    def spawn(self, cmd, env, log):
        p = subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL, stdout=open(self.tmp / log, "wb"),
                             stderr=subprocess.STDOUT, start_new_session=True)
        self.procs.append(p)
        return p

    def start(self):
        model_port, port, real = free_port(), free_port(), free_port()
        serve(Model, model_port)
        serve(front(real), port)
        home, data = self.tmp / "state", self.tmp / "data"
        for d in (home, data):
            d.mkdir()
        url = f"http://127.0.0.1:{model_port}/v1"
        (home / "settings.json").write_text(json.dumps({
            "default_model": "test", "telemetry_enabled": False, "use_claude_code_config": False,
            "custom_models": [{"id": "test", "name": "Test model", "shape": "openai", "credential": "ollama", "model_id": "test", "base_url_override": url},
                              # A team model (the cloud adds these for team accounts), for its notice.
                              {"id": "zwork-team-kimi", "name": "Team test model", "shape": "openai", "credential": "ollama", "model_id": "test", "base_url_override": url}]}))
        (data / "prefs.json").write_text(json.dumps({
            "theme": "dark" if self.args.dark else "light", "local_mode": True, "onboarding_done": True,
            "model": "test", "show_finance": True, **json.loads(self.args.prefs),
            **({"local_mode": False, "cloud_token": "demo", "cloud_user": ANN} if self.args.only == "delete-account" else {})}))
        dead = "http://127.0.0.1:9"
        env = {**os.environ, "HOME": str(self.tmp), "ZWORK_HOME": str(home), "ZWORK_APP_HOME": str(data), "ZWORK_HOST": "127.0.0.1",
               "ZWORK_SIDECAR_TOKEN": TOKEN, "ZWORK_DISABLE_MODELS_FETCH": "1", "ZWORK_NO_RUNTIME": "1", "ZWORK_ERROR_REPORTS": "0",
               "ZWORK_FAKE_TRANSCRIPT": "We agreed to move the launch to Friday. Sam will send the deck by Wednesday.",
               "HTTP_PROXY": dead, "HTTPS_PROXY": dead, "ALL_PROXY": dead, "http_proxy": dead, "https_proxy": dead, "all_proxy": dead,
               "NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}
        if self.args.only == "delete-account":
            env["ZWORK_CLOUD_API_BASE"] = f"http://127.0.0.1:{port}"
        env.pop("WAYLAND_DISPLAY", None)
        # A stand-in OpenCode, so Settings shows the card for other AI apps (`other-apps`).
        env["PATH"] = f"{ROOT / 'crates/zwork-backend/fixtures/bin'}:{env['PATH']}"

        seeding = self.spawn([str(self.backend)], {**env, "ZWORK_PORT": str(real)}, "seed.log")
        wait_healthy(real)
        if not self.args.empty:
            seed(real, home)
        seeding.terminate()
        seeding.wait()

        # The app starts its own backend on ZWORK_PORT. Put it on `real` instead, behind the market data.
        wrapper = self.tmp / "backend.sh"
        wrapper.write_text(f'#!/bin/sh\nZWORK_PORT={real} exec "{self.backend}"\n')
        wrapper.chmod(0o755)
        read, write = os.pipe()
        xvfb = subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", "1600x1000x24", "-nolisten", "tcp"],
                                pass_fds=[write], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self.procs.append(xvfb)
        os.close(write)
        display = os.read(read, 16).decode().strip()
        self.env = {**env, "DISPLAY": f":{display}"}
        self.spawn(["openbox"], self.env, "openbox.log")
        self.proc = self.spawn([str(self.app)], {**self.env, "ZWORK_PORT": str(port), "ZWORK_BACKEND_BIN": str(wrapper)}, "app.log")
        for _ in range(120):
            self.win = self.x("search", "--onlyvisible", "--name", "zWork", check=False).split("\n")[0]
            if self.win:
                break
            if self.proc.poll() is not None:
                sys.exit(f"the app stopped: {(self.tmp / 'app.log').read_text()[-2000:]}")
            time.sleep(0.5)
        else:
            sys.exit("no window after a minute")
        self.port = port
        wait_healthy(port)
        self.x("windowsize", self.win, *self.size)
        self.x("windowmove", self.win, 40, 40)
        self.x("windowfocus", self.win)
        time.sleep(4)

    def x(self, *cmd, check=True):
        return subprocess.run(["xdotool", *map(str, cmd)], env=self.env, check=check, capture_output=True, text=True).stdout.strip()

    def click(self, x, y, wait=1.0):
        """Click a place in the window. Negative numbers count from the right or bottom edge."""
        w, h = self.size
        self.x("mousemove", "--window", self.win, x if x >= 0 else w + x, y if y >= 0 else h + y)
        time.sleep(0.25)  # some buttons only appear under the pointer
        self.x("click", 1)
        time.sleep(wait)

    def key(self, *keys):
        self.x("key", *keys)
        time.sleep(0.8)

    def scroll(self, x, y, clicks):
        self.x("mousemove", "--window", self.win, x if x >= 0 else self.size[0] + x, y)
        self.x("click", "--repeat", abs(clicks), "--delay", 30, 5 if clicks > 0 else 4)
        time.sleep(0.8)

    def shot(self, name):
        if self.proc.poll() is not None:
            sys.exit(f"the app crashed before '{name}': {(self.tmp / 'app.log').read_text()[-3000:]}")
        w, h = self.size
        tag = f"{w}x{h}{'-dark' if self.args.dark else ''}"
        subprocess.run(["import", "-window", self.win, str(Path(self.args.out) / f"{name}-{tag}.png")], env=self.env, check=True)
        print(f"{name}-{tag}.png", flush=True)

    def shot_screen(self, name):
        """The whole screen, for windows outside the app's (quick control and its pointer)."""
        tag = f"{self.size[0]}x{self.size[1]}{'-dark' if self.args.dark else ''}"
        subprocess.run(["import", "-window", "root", str(Path(self.args.out) / f"{name}-{tag}.png")], env=self.env, check=True)
        print(f"{name}-{tag}.png", flush=True)

    def stop(self):
        # The app's backend is its own child, so end each whole process group.
        for p in reversed(self.procs):
            try:
                os.killpg(p.pid, 15)
            except ProcessLookupError:
                pass
        for p in self.procs:
            try:
                p.wait(5)
            except subprocess.TimeoutExpired:
                os.killpg(p.pid, 9)
        if not self.args.keep:
            shutil.rmtree(self.tmp, ignore_errors=True)


# --- The walk ----------------------------------------------------------------

NAV = ["new", "home", "motes", "inbox", "notes", "meetings", "scheduled", "crew", "finance"]  # sidebar, top to bottom
# Settings tabs, in the groups they are listed in.
SETTINGS = [["profile", "account", "usage"], ["general", "appearance", "keys"],
            ["models", "memory", "connectors", "skills", "computer"], ["privacy", "help"]]


def nav(s, name):
    s.click(100, 84 + 34 * NAV.index(name), 2)


def find_chat(s, title):
    """Open a chat through quick search, wherever it sits in the sidebar."""
    nav(s, "home")
    s.key("ctrl+k")
    s.x("type", "--delay", 15, title)
    time.sleep(0.8)
    s.key("Return")
    time.sleep(1.5)


def new_chat(s):
    """The empty new chat, and quick search over it, to set beside the main app's."""
    nav(s, "new")
    s.shot("new-chat")
    s.key("ctrl+k")
    s.shot("search")
    s.key("Escape")


def page(name):
    def walk(s):
        nav(s, name)
        s.shot(name)
        s.scroll(-200, 300, 30)
        s.shot(name + "-end")
    return walk


def home(s):
    """Home in steps, so the widgets at the bottom are seen whole."""
    nav(s, "home")
    s.shot("home")
    for i in range(1, 5):
        s.scroll(-200, 300, 6)
        s.shot(f"home-{i}")


def home_drag(s):
    """Move a Home block by its header, then resize one from its corner."""
    nav(s, "home")
    s.scroll(-200, 300, -40)  # back to the top, after the Home walk

    def drag(x0, y0, x1, y1, mid):
        s.x("mousemove", "--window", s.win, x0, y0)
        s.x("mousedown", 1)
        for i in range(1, 11):
            s.x("mousemove", "--window", s.win, x0 + (x1 - x0) * i // 10, y0 + (y1 - y0) * i // 10)
            time.sleep(0.05)
        time.sleep(0.1)
        s.shot(mid + "-early")  # mid-glide, when a swap just happened
        time.sleep(0.5)
        s.shot(mid)
        s.x("mouseup", 1)
        time.sleep(1)

    drag(500, 469, 500, 200, "home-drag-moving")  # Overnight's header up over Today
    s.shot("home-drag-moved")
    s.x("mousemove", "--window", s.win, 900, 300)
    time.sleep(0.5)
    s.shot("home-drag-hover")  # the corner shows on hover
    drag(704, 254, 1120, 300, "home-drag-sizing")  # Overnight's corner, out to the full width and a little taller
    s.shot("home-drag-sized")


def week(s):
    nav(s, "scheduled")
    s.scroll(-200, 300, -30)  # back to the top, where the List / Week switch is
    s.click(348, 174)
    s.shot("scheduled-week")
    s.scroll(-200, 300, 30)
    s.shot("scheduled-week-end")


def crew_forms(s):
    nav(s, "crew")
    s.click(-367, 87)
    s.shot("crew-join")
    s.scroll(-200, 300, 30)
    s.shot("crew-join-end")
    # New member: the full-window stage, one picture per step, then the arrival after Add.
    nav(s, "crew")
    s.scroll(-200, 300, -30)  # back to the top, where the buttons are
    s.click(751, 156)  # New member, in the row under the title
    s.shot("crew-member")
    s.x("type", "--delay", 15, "Juno")
    s.key("Right")  # in the name field, so the look stays
    s.click(140, -160)  # off the name field: Left/Right change the look now
    s.key("Right")
    s.shot("crew-member-look")
    s.click(-420 + 24 + 50 + 4 + 21, 68)  # Job pill
    s.shot("crew-member-job")
    s.x("type", "--delay", 5, "Each morning, read my new email and list what needs a reply today.")
    s.click(-54, -32)  # Next
    s.shot("crew-member-apps")
    s.click(-210, 300)  # Only the apps I pick
    s.shot("crew-member-apps-pick")
    s.click(-210, 230)  # Every connected app
    s.click(-60, -32, 0.35)  # Add Juno
    s.shot("crew-member-arriving")
    time.sleep(0.6)
    s.shot("crew-member-arrived")
    time.sleep(2)
    s.shot("crew-member-done")
    s.click(400, 290)  # the first member's card opens the stage to edit them
    s.shot("crew-edit")
    s.key("Escape")


def chat(s):
    find_chat(s, LONG_TITLE[:20])
    s.shot("chat")


def live(s):
    """A reply drawn as markdown while it streams: a ```ui card folds in, an open chart waits."""
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    s.x("type", "--delay", 15, "Give me the trip summary")
    s.key("Return")
    time.sleep(0.3)
    for i in range(16):  # a burst, to catch the card folding in
        s.shot(f"live-{i:02d}")
    time.sleep(2.5)
    s.shot("live-chart-wait")
    time.sleep(4)
    s.shot("live-done")


def cards(s):
    """Places as a row of picture cards, and the same row scrolled to its end."""
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    s.x("type", "--delay", 15, "Find some modern hotels in Shanghai")
    s.key("Return")
    time.sleep(5)
    s.shot("cards")


def pilot(s):
    """Quick control from its shortcut: the steps fold in, then the pointer's label settles on its place."""
    s.key("ctrl+shift+space")
    time.sleep(1.5)
    s.x("type", "--delay", 15, "where is send")
    s.x("key", "Return")
    for i in range(10):  # a burst, to catch the folds
        s.shot_screen(f"pilot-{i:02d}")
    time.sleep(2)
    s.shot_screen("pilot-done")


def swipe(s):
    """Two fingers sideways on the sidebar: right goes back to all chats, left brings the project back."""
    nav(s, "home")
    s.scroll(100, 440, -30)
    s.click(100, 432, 1.5)  # a project: the sidebar slides into it
    s.shot("swipe-project")
    for button, name in (("6", "swipe-home"), ("7", "swipe-back")):  # 6 and 7: fingers right and left
        s.x("mousemove", "--window", s.win, 120, 400)
        s.x("click", "--repeat", 4, "--delay", 20, button)
        time.sleep(0.8)
        s.shot(name)
    s.key("ctrl+bracketleft")


def grow(s):
    """The message box grows a line at a time as text is typed."""
    nav(s, "new")
    for i, line in enumerate(("First line", "Second line", "Third line")):
        if i:
            s.x("key", "shift+Return")
        s.x("type", "--delay", 10, line)
    time.sleep(0.6)
    s.shot("grow")
    for i in range(10):  # past the 10-line cap, where it starts to scroll
        s.x("key", "shift+Return")
        s.x("type", "--delay", 5, f"A longer line that runs on and on to reach the edge of the box, number {i}")
    time.sleep(0.6)
    s.shot("grow-full")


def banners(s):
    """A send stopped by the spend limit, then one with no model set up."""
    find_chat(s, LONG_TITLE[:20])
    for text, name in (("I'm over my limit", "banner-limit"), ("no model yet", "banner-setup")):
        s.click(-560, -110)
        s.x("type", "--delay", 15, text)
        s.key("Return")
        time.sleep(2)
        s.shot(name)


def steps(s):
    """A reply that used a tool, while it works: in a group chat the step sits above the member's bubble."""
    find_chat(s, "Launch week")
    s.click(-560, -110)
    s.x("type", "--delay", 15, "@Orla save the packing list file slowly")
    s.key("Return")
    time.sleep(3)
    s.shot("steps-group")
    time.sleep(8)
    s.shot("steps-group-done")
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    s.x("type", "--delay", 15, "Save the packing list file slowly")
    s.key("Return")
    time.sleep(3)
    s.shot("steps-chat")


def recording(s):
    """A meeting recording, started outside the app: the pill in the sidebar on any page, and the live card."""
    rec = call(s.port, "POST", "/api/meetings/start", {})
    mid = rec.get("id") or rec["meeting"]["id"]
    nav(s, "meetings")  # the app picks up a recording it didn't start when Meetings loads
    s.shot("recording-meetings")
    nav(s, "notes")
    time.sleep(1.5)
    s.shot("recording-sidebar")
    s.key("ctrl+shift+b")  # sidebar closed: the pill sits by the window's search button
    time.sleep(1)
    s.shot("recording-compact")
    s.key("ctrl+shift+b")
    call(s.port, "POST", f"/api/meetings/{mid}/stop", {})


def quiet(s):
    """An AI service that stops halfway: the chat says so, then goes on by itself, also with a message waiting.
    Start with ZWORK_TEST_STALL_MINUTE_MS=5200, or it takes minutes."""
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    s.x("type", "--delay", 15, "Please go quiet")
    s.key("Return")
    time.sleep(8)
    s.shot("quiet-1-still-working")
    s.x("type", "--delay", 15, "Use short words")
    s.key("Return")
    time.sleep(38)
    s.shot("quiet-2-waiting")
    time.sleep(16)
    s.shot("quiet-3-went-on")
    print("answered:", [c.split()[-1] for c in Model.calls])


def attach(s):
    """Files on a message: a picture waiting in the box, sent, asked about again; the way back down; and other files."""
    picture = Path(__file__).resolve().parents[2] / "app/src-tauri/icons/icon.png"
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    subprocess.run(["xclip", "-selection", "clipboard", "-t", "image/png", str(picture)], env=s.env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    s.key("ctrl+v")
    time.sleep(2)
    s.shot("attach-1-waiting")
    s.x("type", "--delay", 15, "What is in this?")
    s.key("Return")
    time.sleep(3)
    s.shot("attach-2-sent")
    s.click(1006, 320)  # the sent picture opens full size
    s.shot("attach-2-lightbox")
    s.key("Escape")
    s.click(-560, -110)
    s.x("type", "--delay", 15, "And who made it?")
    s.key("Return")
    time.sleep(3)
    print("the model still knows the file:", any("And who made it" in m and "Attached:" in m for m in Model.asked))
    s.scroll(-400, 300, -12)
    s.shot("attach-3-scrolled-up")
    find_chat(s, "Birthday ideas")
    s.shot("attach-4-files")


def artifacts(s):
    """A diagram and a web page in a reply, then each in the side panel."""
    find_chat(s, "Money map")
    time.sleep(6)
    s.shot("artifacts-1-page")
    s.scroll(-400, 300, -30)
    s.shot("artifacts-2-diagram")
    s.click(-500, 330)
    s.shot("artifacts-3-panel-diagram")
    s.scroll(500 - s.size[0], 300, 40)
    s.click(500 - s.size[0], 300)
    s.shot("artifacts-4-panel-page")


def chat_menu(s):
    nav(s, "home")
    small = s.size[1] < 700
    s.scroll(100, 440, 30 if small else -30)
    s.click(221, -170 if small else 606)
    s.shot("chat-menu-first")
    s.click(-300, 90)  # away
    s.scroll(100, 440, 30)
    s.click(221, -80)
    s.shot("chat-menu-last")
    s.click(-300, 90)
    s.scroll(100, 440, -30)


def menus(s):
    """The sliding hover highlight in menus: the chat row menu, the account menu, a card's menu,
    and the chat's own: mode, crew, microphone, model, Versions and Export."""
    def hover(x, y, name):
        s.x("mousemove", "--window", s.win, x, y)
        time.sleep(0.08)
        s.shot(name + "-moving")
        time.sleep(0.6)
        s.shot(name)

    nav(s, "home")
    s.scroll(100, 440, -30)
    s.click(221, 606)  # a chat's "..." menu; it opens above the row
    s.x("mousemove", "--window", s.win, 120, 448)
    time.sleep(0.6)
    hover(120, 524, "menu-chat")  # down to Export to PDF: the highlight slides
    s.click(-300, 90)
    s.click(60, -24)  # the account menu
    s.x("mousemove", "--window", s.win, 80, s.size[1] - 270)
    time.sleep(0.6)
    hover(80, s.size[1] - 160, "menu-account")
    s.click(-300, 90)
    nav(s, "crew")
    s.click(534, 216)  # the first member card's menu
    s.x("mousemove", "--window", s.win, 470, 250)
    time.sleep(0.6)
    hover(470, 320, "menu-card")
    s.key("Escape")
    find_chat(s, LONG_TITLE[:20])
    s.click(497, 708)  # the composer's mode menu, opening above
    s.x("mousemove", "--window", s.win, 520, 480)
    time.sleep(0.6)
    hover(520, 590, "menu-mode")
    s.key("Escape")
    # (menu, its button, the x to hover at, the first row's y, a row two below); negative counts from the right or bottom.
    # The crew rows assume the three seeded crew members, and Versions the three seeded earlier versions.
    for name, button, x, first, second in (("crew", (633, -52), 700, -270, -190), ("mic", (-172, -52), -330, -144, -100),
                                           ("model", (-385, -52), -480, -388, -260), ("versions", (-290, 30), -420, 75, 175),
                                           ("export", (-200, 30), -250, 68, 99)):
        at = lambda v, size: v if v >= 0 else size + v
        s.click(*button)
        s.x("mousemove", "--window", s.win, at(x, s.size[0]), at(first, s.size[1]))
        time.sleep(0.6)
        hover(at(x, s.size[0]), at(second, s.size[1]), "menu-" + name)
        s.click(*button)  # the button closes its own menu


def models(s):
    """The model menu, and the notice a team model asks for on its first pick."""
    find_chat(s, LONG_TITLE[:20])
    narrow = s.size[0] < 1000  # the message box is narrower, so its model button sits elsewhere
    s.click(-242 if narrow else -385, -48 if narrow else -52)
    s.shot("models")
    s.click(-345 if narrow else -488, -155 if narrow else -159)  # the team model, last in the list
    s.shot("models-team-notice")
    s.key("Escape")


def motes_mic(s):
    """The Motes mic. This box has no microphone, so it shows what a person without one sees."""
    page("motes")(s)
    s.click(-89, -48, 2.0)
    s.shot("motes-mic")


def finance(s):
    page("finance")(s)
    s.scroll(-200, 300, -30)
    for name, x in ("screener", 380), ("calendar", 452), ("portfolio", 523):
        s.click(x, 166, 1.5)
        s.shot("finance-" + name)


def group(s):
    find_chat(s, "Launch week")
    s.shot("group-chat")
    s.click(483, 30)  # Invite, beside the group's name
    s.shot("group-members")
    s.key("Escape")


def project(s):
    nav(s, "home")
    s.scroll(100, 440, -30)
    s.click(100, 432, 1.5)
    s.shot("project")
    s.click(330, 161, 1.5)  # the description opens Edit project
    s.shot("edit-project")
    s.key("Escape")
    s.click(320, 89, 1.5)  # "Projects", back
    s.shot("projects")
    s.key("ctrl+bracketleft")  # the sidebar leaves the project, so nav() finds its rows again


def shortcuts(s):
    nav(s, "home")
    s.key("ctrl+slash")
    s.shot("shortcuts")
    s.key("Escape")


def search(s):
    """Quick search: as it opens, words in any order typed at once, a page, nothing found."""
    nav(s, "home")
    s.key("ctrl+k")
    s.shot("search-open")
    for name, words in [("chat", "regional three"), ("said", "cleaning fee"), ("page", "sett"), ("none", "zebra")]:
        s.key("ctrl+a")
        s.x("type", "--delay", 5, words)
        time.sleep(1)
        s.shot(f"search-{name}")
    s.key("Escape", "ctrl+k")
    s.x("type", "--delay", 5, "sam birthday")
    s.key("Return")
    s.shot("search-went")


def settings_tab(s, name):
    y = 112
    for group in SETTINGS:
        if name in group:
            return s.click(100, y + 32 * group.index(name), 2)
        y += 32 * len(group) + 12


def report(s):
    """The two report forms: a problem from Help (refused, then sent), and one reply."""
    nav(s, "home")
    s.key("ctrl+comma")
    settings_tab(s, "help")
    s.shot("report-help")
    s.click(1022, 687)  # Report
    s.shot("report-empty")
    s.x("type", "--delay", 15, "offline")
    s.key("Tab", "Tab", "Return")  # over Cancel to Send report
    s.shot("report-refused")  # the words are still there
    s.key("shift+Tab", "shift+Tab", "ctrl+a")
    s.x("type", "--delay", 15, "My invoice opens as an empty page.")
    s.key("Tab", "Tab", "Return")
    s.shot("report-sent")
    s.key("Return")
    s.key("Escape")
    find_chat(s, LONG_TITLE[:20])
    s.x("mousemove", "--window", s.win, 700, 484)
    time.sleep(0.6)
    s.shot("report-reply-bar")
    s.click(*map(int, os.environ.get("THUMB_XY", "536,516").split(",")))
    s.shot("report-reply")
    s.key("Escape")
    s.shot("report-closed")


def delete_account(s):
    """Settings, Account, signed in (run it alone): asks, fails once, then works and lands on the sign-in screen."""
    nav(s, "home")
    s.key("ctrl+comma")
    settings_tab(s, "account")
    s.shot("account")
    button = tuple(map(int, os.environ.get("DELETE_XY", "1000,447").split(",")))
    for name in ("account-kept", "account-deleted"):
        s.click(*button)
        s.shot(name + "-question")
        time.sleep(0.7)  # a yes right after the question doesn't count
        s.key("Tab", "Return")
        time.sleep(1.5)
        s.shot(name)


def settings(s):
    nav(s, "home")
    s.key("ctrl+comma")
    for name in sum(SETTINGS, []):
        if name != "appearance":
            settings_tab(s, name)
            s.shot("settings-" + name)
    s.key("Escape")  # back to the page before, with the sidebar


def other_apps(s):
    """Switch on the (stand-in) OpenCode in Settings, pick its model, and let it answer a chat."""
    nav(s, "home")
    s.key("ctrl+comma")
    settings_tab(s, "models")
    s.scroll(-200, 300, 6)
    s.shot("other-apps-off")
    narrow = s.size[0] < 1000
    s.click(-65 if narrow else -141, 363 if narrow else 337, 3)
    s.shot("other-apps-on")
    model = (-110 if narrow else -186, 465 if narrow else 422)
    s.click(*model)
    s.shot("other-apps-models")
    s.key("Down", "Return")  # the first one after "Same as in OpenCode"
    time.sleep(2)
    s.shot("other-apps-picked")
    s.key("Escape")
    nav(s, "new")
    s.click(622 if narrow else 808, 337 if narrow else 430)
    s.shot("other-apps-menu")
    s.scroll(560 if narrow else 700, 200 if narrow else 300, 20)
    s.shot("other-apps-menu-end")
    s.click(440 if narrow else 650, 234 if narrow else 328)
    s.x("type", "--delay", 15, "Tidy my list [oc:step]")
    s.key("Return")
    time.sleep(4)
    s.shot("other-apps-asks")
    s.click(374 if narrow else 714, 400 if narrow else 600, 3)
    s.shot("other-apps-answered")
    nav(s, "new")
    s.click(622 if narrow else 808, 337 if narrow else 430)
    s.click(440 if narrow else 650, 290 if narrow else 383)  # Connect a model…
    s.shot("other-apps-connect")
    s.key("Escape")


def appearance(s):
    nav(s, "home")
    s.key("ctrl+comma")
    settings_tab(s, "appearance")
    s.shot("appearance")
    for part in 2, 3:
        s.scroll(-200, 300, 8 if s.size[1] > 700 else 6)
        s.shot(f"appearance-{part}")
    s.key("Escape")


def keyboard(s):
    """Notes without the mouse: Tab to a row's delete button, look at the question, keep the note."""
    nav(s, "notes")
    s.key("Tab")
    s.shot("keys-1-first")
    s.key("Tab", "Tab", "Tab")  # past New note and the search, the row, then its delete button
    s.shot("keys-2-row-delete")
    s.key("Return")
    s.shot("keys-4-question")
    s.key("Escape")
    s.shot("keys-5-back")


def fades(s):
    """Row buttons fading in on hover (mid-fade, settled, fading out), Home's resize corner, and a
    step's detail opening and closing in a chat."""
    def hover(x, y, name):
        s.x("mousemove", "--window", s.win, x, y)
        time.sleep(0.06)
        s.shot(name + "-mid")
        time.sleep(0.4)
        s.shot(name)

    for screen, y in (("notes", 228), ("meetings", 272)):
        nav(s, screen)
        hover(700, y, "fade-" + screen)
        hover(700, 600, "fade-" + screen + "-out")
    nav(s, "home")
    hover(490, 500, "fade-home-corner")
    find_chat(s, LONG_TITLE[:20])
    s.click(-560, -110)
    s.x("type", "--delay", 15, "Save the packing list file")
    s.key("Return")
    time.sleep(10)
    s.click(440, 445)  # "1 step"
    s.shot("fade-tool")
    # Where the step's row sits at 1180x760 (read off fade-tool); TOOL_XY moves it for other sizes.
    x, y = map(int, os.environ.get("TOOL_XY", "700,487").split(","))
    for name in ("open", "close"):
        s.click(x, y, 0.08)
        s.shot(f"fade-tool-{name}-mid")
        time.sleep(0.5)
        s.shot(f"fade-tool-{name}")


SCREENS = {"new-chat": new_chat, "home": home, "home-drag": home_drag, "chat": chat, "chat-menu": chat_menu, "quiet": quiet, "attach": attach, "artifacts": artifacts, "finance": finance, "meetings": page("meetings"),
           "crew": page("crew"), "crew-forms": crew_forms, "week": week, "group": group, "project": project, "shortcuts": shortcuts, "search": search, "settings": settings, "delete-account": delete_account, "report": report, "other-apps": other_apps, "appearance": appearance,
           "scheduled": page("scheduled"), "notes": page("notes"), "inbox": page("inbox"), "motes": page("motes"), "keyboard": keyboard, "models": models, "motes-mic": motes_mic, "steps": steps, "recording": recording, "menus": menus, "fades": fades, "banners": banners, "live": live, "cards": cards, "pilot": pilot, "swipe": swipe, "grow": grow}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--size", default="1180x760", help="window size; the app allows 860x560 and up")
    ap.add_argument("--dark", action="store_true")
    ap.add_argument("--empty", action="store_true", help="skip the made-up chats, projects and notes: what a new person sees")
    ap.add_argument("--prefs", default="{}", help='more prefs.json fields as JSON, such as \'{"scheme": "nord"}\' for a palette')
    ap.add_argument("--only", default="", help="comma-separated: " + ", ".join(SCREENS))
    ap.add_argument("--bin", help="folder with zwork and rwork-backend (default target/debug)")
    ap.add_argument("--serve", action="store_true", help="start the app and wait for Ctrl+C")
    ap.add_argument("--keep", action="store_true", help="keep the throwaway home folder and logs")
    args = ap.parse_args()
    Path(args.out).mkdir(parents=True, exist_ok=True)
    stage = Stage(args)
    signal.signal(signal.SIGTERM, signal.default_int_handler)  # so `kill` cleans up too
    try:
        stage.start()
        if args.serve:
            print(f"port={stage.port} DISPLAY={stage.env['DISPLAY']} window={stage.win} files={stage.tmp}", flush=True)
            threading.Event().wait()
        for name in filter(None, args.only.split(",")) if args.only else [n for n in SCREENS if n not in ("quiet", "delete-account")]:
            SCREENS[name](stage)
    except KeyboardInterrupt:
        pass
    finally:
        stage.stop()


if __name__ == "__main__":
    main()
