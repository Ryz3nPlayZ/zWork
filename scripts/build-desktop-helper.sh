#!/usr/bin/env bash
# Builds "zWork Desktop Control", the helper app that lets zWork see and use
# other apps on macOS. It is the open-source cua-driver (MIT, trycua/cua),
# re-labelled as part of zWork and placed inside zWork.app/Contents/Helpers.
#
# Why a helper at all: macOS stores Accessibility and Screen Recording grants
# per app identity. The helper has one fixed identity (com.zwork.desktop.control),
# so people see one "zWork Desktop Control" row per permission, and the grant
# survives zWork updates. See docs/DESKTOP_CONTROL_MACOS.md.
#
# The folder keeps the name CuaDriver.app on purpose: the driver only shows
# the macOS permission prompts when it runs from a path containing
# /CuaDriver.app/Contents/MacOS/. macOS shows a bundle's folder name in
# Finder, System Settings and the permission prompts unless the bundle has a
# localized display name, so the name people see comes from
# Resources/en.lproj/InfoPlist.strings (with LSHasLocalizedDisplayName), and
# Info.plist's CFBundleDisplayName matches the folder name as Apple requires.
#
# Usage:  scripts/build-desktop-helper.sh [output-dir]
#   output-dir defaults to app/src-tauri/helpers (gitignored).
# Env:
#   ZWORK_HELPER_SIGN_IDENTITY  codesign identity; default "-" (ad-hoc).
#                               Release builds with a Developer ID pass it.
#   ZWORK_HELPER_TARBALL        use this release tarball instead of downloading.
#   ZWORK_HELPER_UPDATE_LOCK=1  write the new ad-hoc cdhash into the lock file.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LOCK="$ROOT_DIR/scripts/desktop-helper.lock"
OUT_DIR="${1:-$ROOT_DIR/app/src-tauri/helpers}"
ICON="$ROOT_DIR/app/src-tauri/icons/icon.icns"
IDENTITY="${ZWORK_HELPER_SIGN_IDENTITY:--}"
BUNDLE_ID="com.zwork.desktop.control"
DISPLAY_NAME="zWork Desktop Control"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "[desktop-helper] macOS only; nothing to do" >&2
  exit 0
fi

lock_value() { sed -n "s/^$1=//p" "$LOCK" | head -1; }
VERSION="$(lock_value version)"
SHA256="$(lock_value sha256)"
EXPECTED_CDHASH="$(lock_value cdhash)"
[[ -n "$VERSION" && -n "$SHA256" ]] || { echo "[desktop-helper] $LOCK is missing version or sha256" >&2; exit 1; }

STAMP_FILE="$OUT_DIR/.desktop-helper-stamp"
STAMP="$(cat "$LOCK"; echo "identity=$IDENTITY"; shasum -a 256 "$ICON" "$0" | awk "{print \$1}")"
if [[ "${ZWORK_HELPER_UPDATE_LOCK:-0}" != "1" && -f "$STAMP_FILE" && "$(cat "$STAMP_FILE")" == "$STAMP" ]] \
  && codesign --verify --strict "$OUT_DIR/CuaDriver.app" 2>/dev/null; then
  echo "[desktop-helper] $DISPLAY_NAME $VERSION is up to date"
  exit 0
fi

NAME="cua-driver-rs-${VERSION}-darwin-universal"
CACHE_DIR="${XDG_CACHE_HOME:-$HOME/Library/Caches}/zwork-build"
TARBALL="${ZWORK_HELPER_TARBALL:-$CACHE_DIR/$NAME.tar.gz}"

if [[ ! -f "$TARBALL" ]]; then
  mkdir -p "$CACHE_DIR"
  URL="https://github.com/trycua/cua/releases/download/cua-driver-rs-v${VERSION}/${NAME}.tar.gz"
  echo "[desktop-helper] downloading $URL"
  curl -fsSL "$URL" -o "$TARBALL.part"
  mv "$TARBALL.part" "$TARBALL"
fi

ACTUAL_SHA="$(shasum -a 256 "$TARBALL" | awk '{print $1}')"
if [[ "$ACTUAL_SHA" != "$SHA256" ]]; then
  echo "[desktop-helper] checksum mismatch for $TARBALL" >&2
  echo "  expected $SHA256" >&2
  echo "  got      $ACTUAL_SHA" >&2
  exit 1
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/zwork-helper.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
tar -xzf "$TARBALL" -C "$WORK"
SRC_APP="$WORK/$NAME/CuaDriver.app"
[[ -x "$SRC_APP/Contents/MacOS/cua-driver" ]] || { echo "[desktop-helper] no CuaDriver.app in $TARBALL" >&2; exit 1; }

APP="$WORK/out/CuaDriver.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# Copy only what the helper needs. The upstream signature, provisioning
# profile and team entitlements belong to trycua's identity and are dropped.
ditto "$SRC_APP/Contents/MacOS/cua-driver" "$APP/Contents/MacOS/cua-driver"
if [[ -f "$SRC_APP/Contents/MacOS/cua-cursor-theme" ]]; then
  ditto "$SRC_APP/Contents/MacOS/cua-cursor-theme" "$APP/Contents/MacOS/cua-cursor-theme"
fi
cp "$ICON" "$APP/Contents/Resources/AppIcon.icns"
cp "$WORK/$NAME/LICENSE" "$APP/Contents/Resources/LICENSE"
if [[ -f "$WORK/$NAME/THIRD_PARTY_NOTICES.md" ]]; then
  cp "$WORK/$NAME/THIRD_PARTY_NOTICES.md" "$APP/Contents/Resources/THIRD_PARTY_NOTICES.md"
fi
chmod 755 "$APP/Contents/MacOS/"*

# Written in full (not patched with plutil) so the bytes, and therefore the
# ad-hoc signature, are the same on every machine that builds this version.
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>CuaDriver</string>
	<key>CFBundleExecutable</key>
	<string>cua-driver</string>
	<key>CFBundleIconFile</key>
	<string>AppIcon</string>
	<key>CFBundleIdentifier</key>
	<string>${BUNDLE_ID}</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>${DISPLAY_NAME}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${VERSION}</string>
	<key>CFBundleVersion</key>
	<string>${VERSION}</string>
	<key>LSHasLocalizedDisplayName</key>
	<true/>
	<key>LSMinimumSystemVersion</key>
	<string>13.0</string>
	<key>LSUIElement</key>
	<true/>
	<key>NSAppleEventsUsageDescription</key>
	<string>zWork uses this only when a task you asked for needs to talk to another app.</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSScreenCaptureUsageDescription</key>
	<string>zWork looks at the app it is working in, only while it does a task you asked for.</string>
</dict>
</plist>
EOF

mkdir -p "$APP/Contents/Resources/en.lproj"
printf '"CFBundleDisplayName" = "%s";\n"CFBundleName" = "%s";\n' "$DISPLAY_NAME" "$DISPLAY_NAME" \
  > "$APP/Contents/Resources/en.lproj/InfoPlist.strings"

ENT="$WORK/helper.entitlements"
cat > "$ENT" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.security.automation.apple-events</key>
	<true/>
</dict>
</plist>
EOF

SIGN_ARGS=(--force --options runtime -s "$IDENTITY")
if [[ "$IDENTITY" != "-" ]]; then
  SIGN_ARGS+=(--timestamp)
fi
if [[ -f "$APP/Contents/MacOS/cua-cursor-theme" ]]; then
  codesign "${SIGN_ARGS[@]}" -i "$BUNDLE_ID.cursor-theme" "$APP/Contents/MacOS/cua-cursor-theme"
fi
codesign "${SIGN_ARGS[@]}" --entitlements "$ENT" -i "$BUNDLE_ID" "$APP"
codesign --verify --strict "$APP"

CDHASH="$(codesign -dvvv "$APP" 2>&1 | sed -n 's/^CDHash=//p' | head -1)"
if [[ "$IDENTITY" == "-" ]]; then
  if [[ "${ZWORK_HELPER_UPDATE_LOCK:-0}" == "1" ]]; then
    sed -i '' "s/^cdhash=.*/cdhash=$CDHASH/" "$LOCK"
    echo "[desktop-helper] recorded cdhash $CDHASH in $LOCK"
  elif [[ -n "$EXPECTED_CDHASH" && "$CDHASH" != "$EXPECTED_CDHASH" ]]; then
    # A different signature means macOS forgets the grants people gave.
    # The lock holds what the release runner (macos-15) signs; codesign on
    # other macOS versions signs the same bytes differently, so only CI fails.
    echo "[desktop-helper] signature changed: expected $EXPECTED_CDHASH, got $CDHASH" >&2
    if [[ -n "${CI:-}" ]]; then
      echo "  If you meant to change the helper, rerun with ZWORK_HELPER_UPDATE_LOCK=1." >&2
      exit 1
    fi
    echo "  (local build: fine for testing, but grants given to it won't carry over to a release build)" >&2
  fi
fi

mkdir -p "$OUT_DIR"
rm -rf "$OUT_DIR/CuaDriver.app"
ditto "$APP" "$OUT_DIR/CuaDriver.app"
# Read the lock again: ZWORK_HELPER_UPDATE_LOCK may have just changed it.
printf "%s" "$(cat "$LOCK"; echo "identity=$IDENTITY"; shasum -a 256 "$ICON" "$0" | awk "{print \$1}")" > "$STAMP_FILE"
echo "[desktop-helper] built $DISPLAY_NAME $VERSION -> $OUT_DIR/CuaDriver.app (cdhash $CDHASH)"
