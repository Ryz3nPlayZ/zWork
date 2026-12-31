"""Payments, tried for real: the API server and a Postgres against a stand-in Stripe and sign-in.

    DATABASE_URL=postgres://... python3 payment-check.py target/debug/zwork-api

The database must be an empty one to throw away: this creates accounts in it and
briefly renames a table to see what the server does when it can't save.
"""
import hashlib
import hmac
import json
import os
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DB, SECRET = os.environ["DATABASE_URL"], "whsec_trial"
subs, posts, mode = {}, [], {"portal": "ok", "read": "ok", "delete": "ok"}  # what Stripe has, what it was asked, how it behaves
apps = {"eve": ["ca_1", "ca_2"], "ann": ["ca_3"]}  # what each person connected at Composio
forgotten = []  # whose name PostHog was told to drop


class Fake(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send(self, code, body):
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_GET(self):
        if self.path.startswith("/get-session"):  # the cookie is the person's id
            who = self.headers.get("cookie", "")
            return self.send(200, {"user": {"id": who, "email": f"{who}@example.com", "name": who, "emailVerified": True}, "session": {}})
        if self.path.startswith("/connected_accounts?user_ids="):  # one at a time, as if every page held one
            return self.send(200, {"items": [{"id": id} for id in apps.get(self.path.split("=")[1], [])[:1]]})
        if mode["read"] == "down":
            return self.send(500, {"error": "down"})
        sub = subs.get(self.path.rsplit("/", 1)[-1])
        self.send(200, sub) if sub else self.send(404, {"error": {"code": "resource_missing"}})

    def do_DELETE(self):
        id = self.path.rsplit("/", 1)[-1]
        posts.append(("deleted", id))
        if self.path.startswith("/connected_accounts/"):
            for mine in apps.values():
                mine[:] = [app for app in mine if app != id]
            return self.send(200, {})
        if mode["delete"] == "down":
            return self.send(500, {"error": "down"})
        for s in subs.values():
            if s["customer"] == id:
                s["status"] = "canceled"
        self.send(200, {"id": id, "deleted": True})

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("content-length") or 0)).decode()
        if self.path == "/capture/":  # usage information
            forgotten.append((json.loads(raw)["distinct_id"], json.loads(raw)["properties"]["$unset"]))
            return self.send(200, {})
        form = dict(urllib.parse.parse_qsl(raw))
        kind = self.path.removeprefix("/v1/")
        posts.append((kind, form))
        if kind == "customers":
            return self.send(200, {"id": "cus_" + form["metadata[user_id]"]})
        change = "flow_data[type]" in form
        if change and mode["portal"] == "refuses":
            return self.send(400, {"error": {"message": "subscription update feature is disabled"}})
        self.send(200, {"url": f"https://stripe.example/{kind}{'/change' if change else ''}"})


fake = ThreadingHTTPServer(("127.0.0.1", 0), Fake)
base = f"http://127.0.0.1:{fake.server_port}"
threading.Thread(target=fake.serve_forever, daemon=True).start()
api = subprocess.Popen([sys.argv[1]], stdout=subprocess.DEVNULL, env=dict(
    os.environ, STRIPE_API_BASE=base, STRIPE_SECRET_KEY="sk_trial", STRIPE_WEBHOOK_SECRET=SECRET, ENABLE_BILLING="true",
    STRIPE_PRICE_PRO_MONTHLY="price_pro", STRIPE_PRICE_MAX_MONTHLY="price_max", STRIPE_PRICE_PRO_ANNUAL="price_pro_y", STRIPE_PRICE_MAX_ANNUAL="price_max_y",
    AUTH_SESSION_URL=base + "/get-session", AUTH_INTERNAL_BASE=base, COMPOSIO_API_KEY="trial", COMPOSIO_API_BASE=base, POSTHOG_API_KEY="trial", POSTHOG_HOST=base, NO_PROXY="127.0.0.1", no_proxy="127.0.0.1"))


def sql(query):
    return subprocess.run(["psql", DB, "-v", "ON_ERROR_STOP=1", "-tAc", query], stdout=subprocess.PIPE, text=True, check=True).stdout.strip()


def call(path, body=None, headers={}):
    data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
    req = urllib.request.Request("http://127.0.0.1:8080" + path, data, {"content-type": "application/json", **headers})
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=20) as r:
            return r.status, r.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


bad = []


def check(what, got, want):
    print(f"  ok    {what}" if got == want else f"  FAIL  {what}\n        got {got!r}, wanted {want!r}")
    if got != want:
        bad.append(what)


def sub(id, user, price, status="active"):
    """A subscription the way Stripe's newer versions send it."""
    item = {"id": "si_" + id, "price": {"id": price}, "current_period_end": 1800000000}
    return {"id": id, "customer": "cus_" + user, "status": status, "metadata": {"user_id": user}, "items": {"data": [item]}}


def hook(kind, obj):
    raw, t = json.dumps({"id": "evt", "type": kind, "data": {"object": obj}}).encode(), str(int(time.time()))
    sign = hmac.new(SECRET.encode(), t.encode() + b"." + raw, hashlib.sha256).hexdigest()
    return call("/api/webhooks/stripe", raw, {"stripe-signature": f"t={t},v1={sign}"})[0]


def pays(user, id, price):
    """Stripe's events for a new subscription."""
    subs[id] = sub(id, user, price)
    hook("checkout.session.completed", {"customer": "cus_" + user, "subscription": id, "client_reference_id": user})
    hook("customer.subscription.created", subs[id])


def becomes(id, status, event="updated"):
    subs[id]["status"] = status
    hook("customer.subscription." + event, subs[id])


def plan(user):
    return sql(f"select tier from app_users where user_id='{user}'")


def buy(user, tier):
    """Presses a plan's button: the Stripe page it opens, and everything Stripe was asked for."""
    posts.clear()
    code, text = call("/api/billing/checkout", {"tier": tier, "success_url": "https://app/ok", "cancel_url": "https://app/back"}, {"cookie": user})
    page = json.loads(text)["url"].removeprefix("https://stripe.example/") if code == 200 else f"{code} {text}"
    return page, [kind for kind, _ in posts]


CHECKOUT, BILLING, CHANGE = "checkout/sessions", "billing_portal/sessions", "billing_portal/sessions/change"
try:
    for _ in range(120):
        try:
            call("/health")
            break
        except OSError:
            time.sleep(0.25)
    for user in ("ann", "bob", "cat", "dan"):
        call("/api/session", headers={"cookie": user})

    print("What Stripe reports")
    subs["sub_1"] = sub("sub_1", "ann", "price_pro")
    hook("customer.subscription.updated", subs["sub_1"])
    check("paid: Pro", plan("ann"), "pro")
    hook("customer.subscription.created", sub("sub_1", "ann", "price_pro", "incomplete"))
    check("'not paid yet' arriving late changes nothing", plan("ann"), "pro")
    check("the end of the period is known", sql("select subscription_current_period_end is not null from app_users where user_id='ann'"), "t")
    sql("alter table app_users rename to away")
    code = hook("customer.subscription.created", sub("sub_2", "bob", "price_pro"))
    sql("alter table away rename to app_users")
    check("the database fails: Stripe is told to send it again", code, 500)
    pays("bob", "sub_2", "price_pro")
    check("sent again: Pro", plan("bob"), "pro")
    becomes("sub_1", "canceled", "deleted")
    check("cancelled: Free", plan("ann"), "free")

    print("Choosing a plan")
    check("nothing paid yet: a checkout", buy("cat", "pro")[0], CHECKOUT)
    pays("cat", "sub_3", "price_pro")
    check("Pro to Max: the plan they have changes, no second one", buy("cat", "max"), (CHANGE, [BILLING]))
    form = posts[0][1]
    flow = "flow_data[subscription_update_confirm]"
    check("the right plan, price and ways back",
          (form["customer"], form[flow + "[subscription]"], form[flow + "[items][0][price]"], form["return_url"], form["flow_data[after_completion][redirect][return_url]"]),
          ("cus_cat", "sub_3", "price_max", "https://app/back", "https://app/ok"))
    check("Pro again: their billing page", buy("cat", "pro"), (BILLING, [BILLING]))
    mode["portal"] = "refuses"
    check("Stripe doesn't allow the change: still no second plan", buy("cat", "max"), (BILLING, [BILLING, BILLING]))
    mode.update(portal="ok", read="down")
    check("Stripe can't say what they have: still no second plan", buy("cat", "max"), (BILLING, [BILLING]))
    mode["read"] = "ok"
    subs["sub_3"] = sub("sub_3", "cat", "price_max")
    becomes("sub_3", "active")
    check("changed at Stripe: Max", plan("cat"), "max")
    check("Max to Pro: changed, not added", buy("cat", "pro"), (CHANGE, [BILLING]))
    becomes("sub_3", "past_due")
    check("the card was declined: still no second plan", buy("cat", "pro"), (CHANGE, [BILLING]))
    becomes("sub_3", "canceled", "deleted")
    check("cancelled, then back: a checkout", (plan("cat"), buy("cat", "pro")[0]), ("free", CHECKOUT))

    print("Deleting an account")
    # The sign-in server's tables, as it makes them. A made-up person's secret text goes everywhere the server keeps any.
    sql("""create table if not exists "user" (id text primary key, name text not null, email text not null unique, "emailVerified" boolean not null default true, "createdAt" timestamptz not null default now(), "updatedAt" timestamptz not null default now())""")
    sql("""create table if not exists "session" (id text primary key, "expiresAt" timestamptz not null, token text not null unique, "createdAt" timestamptz not null default now(), "updatedAt" timestamptz not null default now(), "userId" text not null references "user"(id))""")
    sql("""create table if not exists "account" (id text primary key, "accountId" text not null, "providerId" text not null, "userId" text not null references "user"(id), "accessToken" text, "createdAt" timestamptz not null default now(), "updatedAt" timestamptz not null default now())""")
    room, alone = "11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"
    for who in ("eve", "ann"):
        call("/api/session", headers={"cookie": who})
        sql(f"""insert into "user" (id, name, email, "emailVerified") values ('auth-{who}', '{who}', '{who.title()}@Example.com', true);
            insert into "session" (id, "expiresAt", token, "userId", "updatedAt") values ('s-{who}', now(), 't-{who}', 'auth-{who}', now());
            insert into "account" (id, "accountId", "providerId", "userId", "accessToken", "updatedAt") values ('a-{who}', 'x', 'google', 'auth-{who}', 'secret-{who}', now());
            insert into app_user_aliases values ('auth-{who}', '{who}');
            insert into desktop_access_tokens (token, user_id, expires_at) values ('d-{who}', '{who}', now() + interval '1 day');
            insert into web_chats (id, user_id, title) values (gen_random_uuid(), '{who}', 'secret-{who}');
            insert into log_reports values ('ZW-{who}', '{who}', '', '', '[{{"name":"x","text":"secret-{who}"}}]', 1);
            insert into gateway_requests (user_id, run_id, request_kind, model_id, estimated_cost_usd, chat_id, request_payload, response_payload)
              values ('{who}', 'r', 'root', 'm', 0.25, 'secret-{who}', '"secret-{who}"', '"secret-{who}"');
            insert into gateway_attempts (request_id, provider_name, model_id, attempt_number, error_message) select id, 'p', 'm', 1, 'secret-{who}' from gateway_requests where user_id = '{who}'""")
    sql(f"""insert into chat_rooms (id, title, owner_id) values ('{room}', 'Trip', 'eve'), ('{alone}', 'secret-eve', 'eve');
        insert into chat_room_members (room_id, user_id) values ('{room}', 'eve'), ('{room}', 'ann'), ('{alone}', 'eve');
        insert into chat_room_messages (room_id, author_id, client_id, body) values ('{room}', 'eve', '1', 'secret-eve'), ('{room}', 'ann', '2', 'secret-ann')""")
    pays("eve", "sub_e", "price_max")

    def traces(who):
        """How many rows in the whole database still hold this person, table by table."""
        tables = sql("select format('%I', tablename) from pg_tables where schemaname = 'public'").split()
        found = {t: sql(f"select count(*) from {t} x where x::text ~* '\\m(auth-|secret-|d-|cus_)?{who}\\M'") for t in tables}
        return {t: n for t, n in found.items() if n != "0"}

    delete = lambda who, email, **by: call("/api/account/delete", {"email": email}, by or {"cookie": who})[0]
    before, anns = traces("eve"), traces("ann")
    check("this person is in every place the server keeps things", len(before) >= 13, True)
    check("not signed in, or another address: nothing is deleted",
          (call("/api/account/delete", {"email": "eve@example.com"})[0], delete("eve", "ann@example.com"), traces("eve") == before), (401, 400, True))
    mode["delete"] = "down"
    check("Stripe can't end the plan: the account stays", (delete("eve", "eve@example.com"), traces("eve") == before, subs["sub_e"]["status"]), (502, True, "active"))
    mode["delete"] = "ok"
    check("again, from the desktop app: done", delete("eve", "Eve@example.com ", authorization="Bearer d-eve"), 204)
    check("the plan has ended and the apps are disconnected", (subs["sub_e"]["status"], apps["eve"]), ("canceled", []))
    check("no trace is left", traces("eve"), {})
    check("usage information loses their name and email", sorted(forgotten), [(id, ["email", "name", "access_code"]) for id in ("auth-eve", "eve")])
    check("Stripe's last event doesn't bring them back", (hook("customer.subscription.deleted", subs["sub_e"]), traces("eve")), (200, {}))
    check("what it cost stays, without the text",
          sql("select model_id || ' ' || estimated_cost_usd || ' ' || (request_payload is null) from gateway_requests where user_id like 'deleted-%'"), "m 0.250000 true")
    check("the group goes on with the other person, the empty one is gone", sql("select id || ' ' || owner_id from chat_rooms"), f"{room} ann")
    anns["chat_rooms"] = "1"  # hers now
    check("the other person has everything", (traces("ann"), apps["ann"]), (anns, ["ca_3"]))

    print("Two checkouts left open at once, both paid")
    pays("dan", "sub_5", "price_max")
    pays("dan", "sub_6", "price_pro")
    check("the higher plan stays", (plan("dan"), sql("select subscription_id from app_users where user_id='dan'")), ("max", "sub_5"))
    check("the extra one is on record for the admin", sql("select metadata->>'subscription' from admin_audit_log where action='extra_subscription'"), "sub_6")
finally:
    api.terminate()
    api.wait()
print(f"{len(bad)} failed" if bad else "all good")
sys.exit(bool(bad))
