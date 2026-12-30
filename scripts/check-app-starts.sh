#!/usr/bin/env bash
# Starts the finished desktop app once and fails if it ends by itself. Every other
# check passes on an app that crashes while it opens its windows.
# Usage: check-app-starts.sh <AppImage or program> [seconds]
# On Linux it needs xvfb and dbus. The app runs in a home folder of its own.
set -euo pipefail

app="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
seconds="${2:-20}"
home="$(mktemp -d)"
trap 'rm -rf "$home" 2>/dev/null || true' EXIT

run=()
[ "$(uname)" = Linux ] && run=(xvfb-run -a dbus-run-session --)
chmod +x "$app"
env -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_CACHE_HOME HOME="$home" APPIMAGE_EXTRACT_AND_RUN=1 \
  ${run[@]+"${run[@]}"} "$app" >"$home/app.log" 2>&1 &
pid=$!

for ((i = 1; i <= seconds; i++)); do
  sleep 1
  if ! kill -0 "$pid" 2>/dev/null; then
    code=0
    wait "$pid" || code=$?
    echo "::error::$(basename "$app") ended by itself after ${i}s (code $code):" >&2
    tail -n 60 "$home/app.log" >&2
    exit 1
  fi
done
kill "$pid" 2>/dev/null || true
echo "$(basename "$app") was still running after ${seconds}s."
