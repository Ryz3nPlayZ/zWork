#!/usr/bin/env python3
"""Opens the package that package.py made, the way a person would, from
/Applications or Program Files. Checks that it stays open, keeps away from the
shipped zWork, and stops cleanly.

For CI machines and other throwaway computers: it uses the real data folder
of the test build and ends its processes. Logs and a screenshot go to smoke/.
"""
import ctypes
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import time
from pathlib import Path

NAME, PORT, SHIPPED_PORT = "zWork Test", 8797, 8787
RS = Path(__file__).resolve().parent.parent
MAC = sys.platform == "darwin"
APP = (Path("/Applications") if MAC else Path(os.environ["PROGRAMFILES"])) / (f"{NAME}.app" if MAC else NAME)
BASE = Path.home() / "Library/Application Support" if MAC else Path(os.environ["LOCALAPPDATA"])
DATA, SHIPPED_DATA = BASE / NAME, BASE / "zWork"
BACKEND = "rwork-backend"
OUT = RS / "smoke"
# Seconds until a screen must be drawn. The first start gets longer: the system
# checks a new app, and a slow Mac runner needed 12. A later start took 11 on
# Windows while the app froze itself, and at most 6 on the slowest Mac runner.
START_LIMIT = {"Login": 30, "Main": 10}
OUT.mkdir(exist_ok=True)


def run(*cmd):
    r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, errors="replace")
    return (r.stdout + r.stderr).strip()


def pids(name):
    if MAC:
        # The full path, so nothing else with a similar name counts.
        return {int(p) for p in run("pgrep", "-f", f"{APP}/Contents/MacOS/{name}").split()}
    rows = run("tasklist", "/FI", f"IMAGENAME eq {name}.exe", "/FO", "CSV", "/NH").splitlines()
    return {int(r.split('","')[1]) for r in rows if r.startswith('"')}


def listening(port):
    with socket.socket() as s:
        s.settimeout(2)
        return s.connect_ex(("127.0.0.1", port)) == 0


def files():
    return {(str(p.relative_to(APP)), p.stat().st_size, p.stat().st_mtime) for p in APP.rglob("*") if p.is_file()}


def wait_until(what, test, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if test():
            return print(f"ok: {what}")
        time.sleep(0.5)
    check(what, False)


def check(what, ok):
    print(f"{'ok' if ok else 'FAILED'}: {what}", flush=True)
    if not ok:
        screenshot("failed")
        for f in sorted(OUT.iterdir()):
            if f.suffix in (".log", ".txt"):
                print(f"--- {f.name}\n{f.read_text('utf-8', 'replace')[-3000:]}")
        log = DATA / "backend.log"
        print(f"--- {log}\n{log.read_text('utf-8', 'replace')[-6000:] if log.exists() else 'missing'}")
        for p in pids(NAME) | pids(BACKEND):
            force(p)
        sys.exit(1)


def force(pid):
    run("kill", "-9", pid) if MAC else run("taskkill", "/F", "/PID", pid)


def open_app():
    if MAC:
        # Like a double-click in Finder: the working folder is "/".
        print(run("open", "--stdout", OUT / "app.log", "--stderr", OUT / "app.log", APP))
    else:
        with open(OUT / "app.log", "ab") as log:
            subprocess.Popen([APP / f"{NAME}.exe"], cwd="C:\\", stdout=log, stderr=log)


def open_again():
    """A second start of the same program. Not `open` on macOS: that only
    activates the app that is running."""
    exe = APP / "Contents/MacOS" / NAME if MAC else APP / f"{NAME}.exe"
    with open(OUT / "second.log", "ab") as log:
        return subprocess.Popen([exe], stdout=log, stderr=log)


def freeze(pid, on):
    if MAC:
        os.kill(pid, signal.SIGSTOP if on else signal.SIGCONT)
    else:
        k, nt = ctypes.WinDLL("kernel32"), ctypes.WinDLL("ntdll")
        k.OpenProcess.restype = ctypes.c_void_p
        handle = ctypes.c_void_p(k.OpenProcess(0x0800, False, pid))  # PROCESS_SUSPEND_RESUME
        (nt.NtSuspendProcess if on else nt.NtResumeProcess)(handle)
        k.CloseHandle(handle)


def in_front():
    """The process whose window is in front."""
    if MAC:
        found = re.search(r"\d+", run("lsappinfo", "info", "-only", "pid", run("lsappinfo", "front")))
        return int(found[0]) if found else None
    user, pid = ctypes.WinDLL("user32"), ctypes.c_ulong()
    user.GetForegroundWindow.restype = ctypes.c_void_p
    user.GetWindowThreadProcessId(ctypes.c_void_p(user.GetForegroundWindow()), ctypes.byref(pid))
    return pid.value


def start_app(screen):
    """Opens the app and waits for the app's own note in backend.log that it has
    drawn `screen`. A picture can't tell a slow start from a stuck one."""
    log = DATA / "backend.log"
    seen = log.stat().st_size if log.exists() else 0
    opened = time.time()
    open_app()

    def reached():
        new = log.read_bytes()[seen:].decode("utf-8", "replace") if log.exists() else ""
        return re.search(rf"\[start\] {screen} shown after \d+ ms", new)

    wait_until(f"it shows the {screen} screen within {START_LIMIT[screen]} seconds", reached, START_LIMIT[screen])
    print(f"start time, {screen}: {time.time() - opened:.1f} s from opening it; its log:")
    for line in log.read_bytes()[seen:].decode("utf-8", "replace").splitlines():
        if "[start]" in line:
            print(f"  {line}")


def quit_app():
    # macOS: what Quit in the Dock sends. Windows: what the close button sends.
    print(run("osascript", "-e", f'tell application "{APP}" to quit') if MAC else run("taskkill", "/IM", f"{NAME}.exe"))


def screenshot(name):
    path = OUT / f"{name}.png"
    if MAC:
        run("screencapture", "-x", path)
    else:
        run("powershell", "-NoProfile", "-Command",
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing;"
            "$b=[Windows.Forms.Screen]::PrimaryScreen.Bounds;"
            "$i=New-Object Drawing.Bitmap $b.Width,$b.Height;"
            f"[Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size);$i.Save('{path}')")


shutil.copytree(RS / "dist" / APP.name, APP)  # fails if one is installed already
assert not listening(PORT) and not listening(SHIPPED_PORT) and not SHIPPED_DATA.exists()
before = files()

start_app("Login")
time.sleep(10)
check("the app is still open 10 seconds later", len(pids(NAME)) == 1)
wait_until("its backend answers on its own port", lambda: listening(PORT), 15)
first = pids(BACKEND)
check(f"one backend is running {first}", len(first) == 1)
check("nothing uses the shipped app's port", not listening(SHIPPED_PORT))
check("its data is in its own folder", (DATA / "state").is_dir())
check("the shipped app's data folder was not created", not SHIPPED_DATA.exists())
if not MAC:
    # What the shipped app does each time it starts its backend.
    print(run("taskkill", "/F", "/IM", "zwork-backend.exe"))
    check("the shipped app's cleanup leaves it alone", pids(BACKEND) == first)
screenshot("open")

app = pids(NAME)
if MAC:
    run("open", "-a", "Finder")
else:
    subprocess.Popen(["notepad.exe"])
time.sleep(3)
print(f"another app is in front: {in_front()}, zWork is {app}")
opened = time.time()
second = open_again()
try:
    code = second.wait(8)
except subprocess.TimeoutExpired:
    code = "still running"
check(f"opened a second time, the second one ends by itself ({code}, {time.time() - opened:.1f} s)", code == 0)
time.sleep(3)
check(f"one app {pids(NAME)} and one backend {pids(BACKEND)} remain, the same ones", pids(NAME) == app and pids(BACKEND) == first)
check("and its backend still answers", listening(PORT))
print(f"in front after the second start: {in_front()}")
screenshot("second-start")

for p in app:
    freeze(p, True)
second = open_again()
time.sleep(16)
check("while the first one hangs, the second one stays to say so", second.poll() is None)
screenshot("first-one-hangs")
force(second.pid)
second.wait()
for p in app:
    freeze(p, False)
time.sleep(3)
check("and the first one carries on afterwards", pids(NAME) == app and pids(BACKEND) == first and listening(PORT))

# Next time, go past sign-in so there is a picture of the main window too.
prefs = DATA / "prefs.json"
saved = json.loads(prefs.read_text("utf-8")) if prefs.exists() else {}
prefs.write_text(json.dumps(saved | {"local_mode": True, "onboarding_done": True}), "utf-8")

for p in pids(NAME):
    force(p)
time.sleep(2)
check(f"a force quit leaves its backend {pids(BACKEND)} behind", pids(BACKEND) == first and listening(PORT))
start_app("Main")
check(f"after a force quit it opens with a new backend {pids(BACKEND)}, the old one is gone",
      len(pids(BACKEND)) == 1 and pids(BACKEND) != first and listening(PORT))
time.sleep(5)
check("and stays open", len(pids(NAME)) == 1)
screenshot("main")

quit_app()
wait_until("quitting closes the app", lambda: not pids(NAME), 15)
wait_until("quitting stops the backend", lambda: not pids(BACKEND) and not listening(PORT), 5)
check("nothing in the app's own folder changed", files() == before)
shutil.copy2(DATA / "backend.log", OUT)
