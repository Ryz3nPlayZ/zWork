#!/usr/bin/env python3
"""Plumbing check: does every backend call the GPUI app makes reach a real route?

The app (crates/zwork-app) talks to two servers:
  * the local backend (crates/zwork-backend), checked live: this script starts
    it on a spare port with a throwaway home folder and requests every path.
    A 404 with an empty body is axum's "no such route", so the wire is dead.
    Any other answer (200, 400, 401, 405, a JSON 404 like "chat not found")
    means a handler exists.
  * the cloud API (cloud-src/api), checked by reading its route table, since
    tests never call production.

Usage (from zwork-rs/):
    cargo build -p rwork-backend
    python3 scripts/plumbing-check.py            # exit 1 if any wire is dead
    python3 scripts/plumbing-check.py --list     # also print every live wire
    python3 scripts/plumbing-check.py --parity   # only list what the current
                                                 # app calls and this one doesn't

It never touches port 8787 (the owner's running app).
"""
import os
import re
import socket
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent          # zwork-rs/
APP_SRC = ROOT / "crates" / "zwork-app" / "src"
CLOUD_ROUTES = ROOT.parent / "cloud-src" / "api" / "src"
# Placeholders whose value is one of a few literals: check each one.
CHOICES = {"action": ["approve", "reject"], "ext": ["docx", "pdf"]}
# Calls that go to the cloud client, not the local backend. Lines that use
# `self.call(` (the cloud client's request helper in api.rs) count as cloud too.
CLOUD_PATHS = {
    "/api/session",
    "/api/desktop/auth/exchange",
    "/api/desktop/auth/logout",
    "/api/desktop/auth/start",
    "/api/team/redeem",
    "/api/dev/redeem-coupon",
}
TOKEN = "plumbing-check-token"
# Page routes that exist but answer an unknown id with a bare 404 (they serve
# HTML, not JSON), so the probe can't tell them from a missing route. Each is
# registered in zwork-backend: widgets.rs page_handler, fileopen.rs html_page.
BARE_404_ROUTES = [re.compile(r) for r in (r"^/api/widgets/[^/]+/page$", r"^/api/files/page/[^/]+/.*$")]


def expand(path):
    m = re.search(r"\{(\w*)\}", path)
    if not m:
        return [path]
    vals = CHOICES.get(m.group(1), ["qa-x"])
    return [q for v in vals for q in expand(path[:m.start()] + v + path[m.end():])]


def app_paths():
    """Every /api/... string literal in the app: {path: (where, is_cloud)}."""
    found = {}
    for f in sorted(APP_SRC.rglob("*.rs")):
        for n, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
            for lit in re.findall(r'"([^"]*?/api/[^"]*)"', line):
                if " HTTP/" in lit:          # raw health probe
                    continue
                raw = lit[lit.index("/api/"):].split("?")[0]
                for path in expand(raw):
                    is_cloud = "self.call(" in line or raw in CLOUD_PATHS or "tryzwork.app" in lit
                    found.setdefault(path, (f"{f.relative_to(ROOT)}:{n}", is_cloud))
    return found


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    if port == 8787:
        return free_port()
    return port


def probe(base, path):
    req = urllib.request.Request(base + path, headers={"x-zwork-token": TOKEN})
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, b""
    except urllib.error.HTTPError as e:
        return e.code, e.read()
    except Exception as e:                    # timeouts on streaming routes
        return 0, str(e).encode()


def cloud_route_patterns():
    pats = []
    for f in CLOUD_ROUTES.rglob("*.rs"):
        for r in re.findall(r'\.route\(\s*"([^"]+)"', f.read_text(encoding="utf-8")):
            pats.append(re.compile("^" + re.sub(r"[:*][A-Za-z_]+|\{[^}]+\}", "[^/]+", r) + "$"))
    return pats


def parity():
    """Backend paths the current React app calls that the GPUI app never does.

    Each one is a feature (or a piece of one) the port hasn't wired yet.
    """
    web = ROOT.parent / "app" / "src"
    # In api.ts/store.ts but no React screen calls them, so there is nothing to match.
    # /state is saved by a widget page through its iframe bridge; GPUI opens widget pages in the browser.
    # /auth/sign-out clears the web cookie session only (`!IS_TAURI`); the desktop signs out with /desktop/auth/logout.
    # /activity-logs (getActivityLogs), /composio/config (setComposioConfig) and /events/* (createEvent,
    # deleteEvent) are defined but no screen calls them.
    # /chats/*/messages/* PATCH (patchMessage) is defined but nothing calls it.
    # /chats/*/next-run (queueNextRun) and /chats/*/queue/mode (setQueueModes) sit behind store actions no
    # screen reaches: the composer only queues "steer" and "follow_up", and nothing sets queue modes.
    # /desktop/windows and its /screenshot feed the Share Window picker, opened only from the floating
    # companion overlay's tools menu (ChatInput isOverlay); GPUI has no companion overlay.
    unused = {"/api/tasks", "/api/tasks/*", "/api/tasks/*/column", "/api/user-md",
              "/api/projects/*/files/*", "/api/widgets/*/state",
              "/api/auth/sign-out", "/api/activity-logs", "/api/composio/config", "/api/events/*",
              "/api/chats/*/messages/*", "/api/chats/*/next-run", "/api/chats/*/queue/mode",
              "/api/desktop/windows", "/api/desktop/windows/*/screenshot"}
    # A `${` the scan cut off (at a space) is an optional query: `/api/notes${q ? ...`.
    norm = lambda p: re.sub(r"qa-x|[^/]*\$\{[^}]*\}[^/]*", "*", re.sub(r"\$\{[^}]*$", "", p).split("?")[0]).rstrip("/")
    ours = {norm(p) for p in app_paths()}
    theirs = {}
    for f in sorted(web.rglob("*.ts*")):
        for n, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
            for lit in re.findall(r'[`"\']((?:\$\{[^}]*\})?/api/[^`"\'\s]*)', line):
                p = norm(lit[lit.index("/api/"):])
                # A cut-off literal (`.../gate/${allow ? "approve" : ...`) only fixes a prefix.
                cut = re.search(r"\$\{[^}]*$", lit) and any(o.startswith(p + "/") for o in ours)
                if p not in ours and p not in unused and not cut:
                    theirs.setdefault(p, f"app/src/{f.relative_to(web)}:{n}")
    groups = {}
    for p, where in sorted(theirs.items()):
        groups.setdefault(p.split("/")[2], []).append((p, where))
    print(f"{len(theirs)} backend paths the current app uses and the GPUI app doesn't, by area:\n")
    for area, items in sorted(groups.items(), key=lambda kv: -len(kv[1])):
        print(f"{area} ({len(items)})")
        for p, where in items:
            print(f"    {p}   ({where})")


def main():
    if "--parity" in sys.argv:
        return parity()
    listing = "--list" in sys.argv
    paths = app_paths()
    local = {p: w for p, (w, c) in paths.items() if not c}
    cloud = {p: w for p, (w, c) in paths.items() if c}

    exe = ROOT / "target" / "debug" / ("rwork-backend.exe" if os.name == "nt" else "rwork-backend")
    if not exe.exists():
        sys.exit(f"{exe} missing: run `cargo build -p rwork-backend` first")

    port = free_port()
    home = tempfile.mkdtemp(prefix="zwork-plumbing-")
    env = dict(os.environ, ZWORK_HOME=home, ZWORK_HOST="127.0.0.1",
               ZWORK_PORT=str(port), ZWORK_SIDECAR_TOKEN=TOKEN)
    log = open(Path(home) / "backend.log", "wb")
    proc = subprocess.Popen([str(exe)], cwd=home, env=env, stdout=log, stderr=subprocess.STDOUT)
    base = f"http://127.0.0.1:{port}"
    dead = []
    try:
        for _ in range(120):
            if probe(base, "/api/health")[0] == 200:
                break
            if proc.poll() is not None:
                sys.exit(f"backend exited early, log: {home}/backend.log")
            time.sleep(0.5)
        else:
            sys.exit(f"backend never became healthy, log: {home}/backend.log")

        for path, where in sorted(local.items()):
            status, body = probe(base, path)
            ok = not (status == 404 and not body.strip())
            if not ok and any(r.match(path) for r in BARE_404_ROUTES):
                ok = True
            if not ok:
                dead.append(("local", path, where))
            elif listing:
                print(f"  ok    {status:>3}  {path}")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
    shutil.rmtree(home, ignore_errors=True)  # 700 MB once the document tools are in it; kept after a failed start, for its log

    if CLOUD_ROUTES.exists():
        pats = cloud_route_patterns()
        for path, where in sorted(cloud.items()):
            if not any(p.match(path) for p in pats):
                dead.append(("cloud", path, where))
            elif listing:
                print(f"  ok  cloud  {path}")

    print(f"{len(local)} local and {len(cloud)} cloud paths checked, {len(dead)} dead")
    for side, path, where in dead:
        print(f"  DEAD  {side:5}  {path}   (called at {where})")
    sys.exit(1 if dead else 0)


if __name__ == "__main__":
    main()
