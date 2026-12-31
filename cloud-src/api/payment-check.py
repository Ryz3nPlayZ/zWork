"""Payments and the owner's alerts, tried for real: the API server and a Postgres against a stand-in Stripe and sign-in.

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
subs, posts, mode = {}, [], {"portal": "ok", "read": "ok"}  # what Stripe has, what it was asked, how it behaves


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
        if mode["read"] == "down":
            return self.send(500, {"error": "down"})
        sub = subs.get(self.path.rsplit("/", 1)[-1])
        self.send(200, sub) if sub else self.send(404, {"error": {"code": "resource_missing"}})

    def do_POST(self):
        form = dict(urllib.parse.parse_qsl(self.rfile.read(int(self.headers.get("content-length") or 0)).decode()))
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
    os.environ, STRIPE_API_BASE=base, STRIPE_SECRET_KEY="sk_trial", STRIPE_WEBHOOK_SECRET=SECRET, ENABLE_BILLING="true", OWNER_EMAILS="owner@example.com",
    STRIPE_PRICE_PRO_MONTHLY="price_pro", STRIPE_PRICE_MAX_MONTHLY="price_max", STRIPE_PRICE_PRO_ANNUAL="price_pro_y", STRIPE_PRICE_MAX_ANNUAL="price_max_y",
    AUTH_SESSION_URL=base + "/get-session", AUTH_INTERNAL_BASE=base, NO_PROXY="127.0.0.1", no_proxy="127.0.0.1"))


def sql(query):
    return subprocess.run(["psql", DB, "-tAc", query], capture_output=True, text=True, check=True).stdout.strip()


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

    print("Two checkouts left open at once, both paid")
    pays("dan", "sub_5", "price_max")
    pays("dan", "sub_6", "price_pro")
    check("the higher plan stays", (plan("dan"), sql("select subscription_id from app_users where user_id='dan'")), ("max", "sub_5"))
    check("the extra one is on record for the admin", sql("select metadata->>'subscription' from admin_audit_log where action='extra_subscription'"), "sub_6")

    print("The owner hears about it")
    def report(name, text, headers={}):
        files = [{"name": name, "text": text}, {"name": "backend.log", "text": "a log line"}]
        return call("/api/logs/report", {"app_version": "0.8.8", "os": "macos", "files": files}, headers)[0]

    def waiting(what):
        return sql(f"select {what} from owner_mail order by id desc limit 1")

    check("a problem report is taken", report("problem.json", json.dumps({"note": "It's stuck", "where": "crash"}), {"cookie": "ann"}), 200)
    check("one email waits, and a reply reaches the person", waiting("recipients || ' ' || reply_to"), "owner@example.com ann@example.com")
    check("it holds their words, not their logs", waiting("body like '%It''s stuck%' and body not like '%a log line%'"), "t")
    error = {"kind": "crash", "provider": "", "message": "index out of bounds", "app_version": "0.8.8"}
    count = lambda: sql("select count(*) from owner_mail")
    call("/api/errors/report", {**error, "install_id": "one"})
    check("an error on one computer: no email", count(), "1")
    for install in ("two", "two", "three"):
        call("/api/errors/report", {**error, "install_id": install})
    check("on a second computer: one email, and only one", (count(), waiting("subject")), ("2", "App error · Crash: index out of bounds"))
    sql("insert into owner_mail (recipients, subject, body) select 'o', 's', 'b' from generate_series(1, 600)")
    check("a flood: the report is still saved, no more email rows", (report("problem.json", '{"note":"x"}'), count()), (200, "602"))
finally:
    api.terminate()
    api.wait()
print(f"{len(bad)} failed" if bad else "all good")
sys.exit(bool(bad))
