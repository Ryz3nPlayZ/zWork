#!/usr/bin/env python3
"""Does the built app open? Starts it for 15 seconds and fails if it stops, panics or shows no window.

    cargo build -p zwork-app -p rwork-backend
    python3 scripts/launch-check.py   # on Linux: apt-get install xvfb xdotool mesa-vulkan-drivers

The app gets a throwaway home folder, a random port (never 8787) and a dead
proxy, so it touches no real data, account or service. It quits by itself when
it can't open its window, so staying alive counts everywhere; Linux and Windows
also look for the window. Linux gets its own virtual screen.
"""
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SECONDS = 15
WINDOW_SECONDS = 60  # software drawing on a busy CI machine is slow to start


def free_port():
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        if port != 8787:
            return port


def virtual_screen():
    """Starts Xvfb on a free display and returns (process, display name)."""
    read, write = os.pipe()
    xvfb = subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", "1600x1000x24", "-nolisten", "tcp"],
                            pass_fds=[write], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    os.close(write)
    number = os.read(read, 16).decode().strip()
    if not number:
        sys.exit("Xvfb didn't start")
    return xvfb, f":{number}"


def has_window(env):
    """True or False, or None where there is no simple way to ask (macOS)."""
    if sys.platform == "win32":
        import ctypes
        hwnd = ctypes.windll.user32.FindWindowW(None, "zWork Test")
        return bool(hwnd and ctypes.windll.user32.IsWindowVisible(hwnd))
    if sys.platform == "linux":
        return subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^zWork Test$"], env=env, capture_output=True).returncode == 0
    return None


def stop(app):
    # The app's backend is its own child, so end the whole tree.
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(app.pid)], capture_output=True)
    else:
        try:
            os.killpg(app.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    app.wait()


def main():
    for tool in ("Xvfb", "xdotool") if sys.platform == "linux" else ():
        if not shutil.which(tool):
            sys.exit(f"{tool} is missing: see the apt-get line at the top of this file")
    ext = ".exe" if sys.platform == "win32" else ""
    target = Path(__file__).resolve().parent.parent / "target" / "debug"
    exe, backend = target / f"zwork{ext}", target / f"rwork-backend{ext}"
    for f in (exe, backend):
        if not f.is_file():
            sys.exit(f"{f} is missing: cargo build -p zwork-app -p rwork-backend")

    tmp = Path(tempfile.mkdtemp(prefix="zwork-launch-"))
    (tmp / "state").mkdir()
    (tmp / "state" / "settings.json").write_text(json.dumps({"telemetry_enabled": False}))
    dead = "http://127.0.0.1:9"
    env = {**os.environ, "HOME": str(tmp), "ZWORK_HOME": str(tmp / "state"), "ZWORK_APP_HOME": str(tmp / "data"),
           "ZWORK_PORT": str(free_port()), "ZWORK_BACKEND_BIN": str(backend), "ZWORK_NO_RUNTIME": "1",
           "ZWORK_DISABLE_MODELS_FETCH": "1", "ZWORK_ERROR_REPORTS": "0", "RUST_BACKTRACE": "1",
           "HTTP_PROXY": dead, "HTTPS_PROXY": dead, "ALL_PROXY": dead, "NO_PROXY": "127.0.0.1,localhost"}
    env.pop("WAYLAND_DISPLAY", None)
    xvfb = None
    if sys.platform == "linux":
        xvfb, env["DISPLAY"] = virtual_screen()
    log = tmp / "app.log"
    with log.open("wb") as out:
        app = subprocess.Popen([str(exe)], env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=out,
                               start_new_session=sys.platform != "win32")
    problem, started, window = None, time.monotonic(), False
    try:
        while problem is None:
            time.sleep(0.5)
            ran = time.monotonic() - started
            window = window or has_window(env)
            if app.poll() is not None:
                problem = f"the app stopped after {ran:.0f}s (exit code {app.returncode})"
            elif "panicked at" in log.read_text(errors="replace"):
                problem = "the app panicked"
            elif window is False and ran > WINDOW_SECONDS:
                problem = f"no window after {WINDOW_SECONDS}s"
            elif window is not False and ran > SECONDS:
                break
    finally:
        stop(app)
        if xvfb:
            xvfb.terminate()
            xvfb.wait()
    text = log.read_text(errors="replace")
    shutil.rmtree(tmp, ignore_errors=True)
    if problem:
        sys.exit(f"FAILED: {problem}\n--- app output ---\n{text[-6000:]}")
    print(f"OK: the app stayed open for {SECONDS}s" + (" and shows its window" if window else ""))


if __name__ == "__main__":
    main()
