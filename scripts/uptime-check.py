#!/usr/bin/env python3
"""Is zWork up? Asks what a person's app and browser ask. `.github/workflows/uptime.yml`
runs it every 15 minutes; when something is down the run fails and GitHub emails the owner.

    python3 scripts/uptime-check.py
"""
import json
import socket
import ssl
import sys
import time
import urllib.error
import urllib.request

LATEST = "https://github.com/Ryz3nPlayZ/zWork/releases/latest/download/"
CERT_DAYS = 10  # they renew by themselves about 30 days ahead, so fewer means that broke


def get(url, headers={}):
    """(status, first part of the body). A refusal is an answer too."""
    req = urllib.request.Request(url, headers={"user-agent": "zwork-uptime", **headers})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            return r.status, r.read(200_000).decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, ""


def says(url, status, text="", **kw):
    code, body = get(url, **kw)
    if code != status or text not in body:
        return f"answered {code}, expected {status}" + (f' with "{text}"' if text and code == status else "")


def certificate(host):
    context = ssl.create_default_context()
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    with socket.create_connection((host, 443), timeout=20) as s, context.wrap_socket(s, server_hostname=host) as tls:
        left = (ssl.cert_time_to_seconds(tls.getpeercert()["notAfter"]) - time.time()) / 86400
    print(f"      {host}'s certificate: {left:.0f} days left")
    if left < CERT_DAYS:
        return f"its certificate ends in {left:.0f} days"


def downloads():
    """The app's update file, and the first bytes of every installer in it and on the website."""
    code, body = get(LATEST + "latest.json")
    if code != 200:
        return f"the update file answered {code}"
    files = {build["url"] for build in json.loads(body)["platforms"].values()} | {LATEST + "zWork-macos-universal.dmg"}
    for url in sorted(files):
        if problem := says(url, 206, headers={"range": "bytes=0-99"}):
            return f"{url.rsplit('/', 1)[-1]} {problem}"


CHECKS = {
    "Website": lambda: says("https://tryzwork.app", 200, "zWork"),
    "Web app": lambda: says("https://app.tryzwork.app", 200, "zWork"),
    "Server": lambda: says("https://api.tryzwork.app/health", 200, "OK"),
    "Sign-in": lambda: says("https://api.tryzwork.app/api/auth/ok", 200, "true"),
    # A made-up token: only the database can say it's unknown. 500 means the database is down.
    "Accounts": lambda: says("https://api.tryzwork.app/api/session", 401, headers={"authorization": "Bearer uptime-check"}),
    "Certificate": lambda: certificate("api.tryzwork.app"),
    "Downloads and updates": downloads,
}


def problem_with(check):
    try:
        return check()
    except Exception as e:  # no answer at all
        return f"no answer ({e})"


down = CHECKS
for attempt in range(3):  # a blip isn't an outage
    if attempt:
        time.sleep(45)
    found = {name: problem_with(check) for name, check in down.items()}
    down = {name: CHECKS[name] for name, problem in found.items() if problem}
    if not down:
        break
for name in CHECKS:
    print(f"{'DOWN' if name in down else 'ok  '}  {name}" + (f": {found[name]}" if name in down else ""))
if down:
    print("::error title=zWork is down::" + "; ".join(f"{name}: {found[name]}" for name in down))
sys.exit(bool(down))
