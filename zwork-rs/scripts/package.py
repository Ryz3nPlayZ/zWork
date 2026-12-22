#!/usr/bin/env python3
"""Builds the installable test package from target/release, then checks it.

    cargo build --release -p zwork-app -p rwork-backend --features rwork-backend/whisper
    python3 scripts/package.py

macOS:   dist/zWork Test.app (and dist/*.zip of it)
Windows: dist/zWork Test/ (exe, backend, Resources)

No certificate, on purpose. See docs/NATIVE_PACKAGING.md in the repo root.
"""
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

NAME = "zWork Test"  # same as APP_NAME in crates/zwork-app/src/backend.rs
RS = Path(__file__).resolve().parent.parent
REPO = RS.parent
TAURI = REPO / "app/src-tauri"
MAC = sys.platform == "darwin"
EXE = "" if MAC else ".exe"

version = re.search(r'^version = "(.+)"', (RS / "Cargo.toml").read_text("utf-8"), re.M).group(1)
dist = RS / "dist"
shutil.rmtree(dist, ignore_errors=True)
if MAC:
    app = dist / f"{NAME}.app"
    bin_dir, res = app / "Contents/MacOS", app / "Contents/Resources"
else:
    app = dist / NAME
    bin_dir, res = app, app / "Resources"
bin_dir.mkdir(parents=True)

# Not "zWork.exe" / "zwork-backend.exe": the shipped app and its installer stop
# programs with those names.
shutil.copy2(RS / f"target/release/zwork{EXE}", bin_dir / f"{NAME}{EXE}")
shutil.copy2(RS / f"target/release/rwork-backend{EXE}", bin_dir / f"rwork-backend{EXE}")
shutil.copytree(REPO / "zWork-Skills", res / "zWork-Skills")

wanted = [bin_dir / f"{NAME}{EXE}", bin_dir / f"rwork-backend{EXE}"]
if MAC:
    shutil.copy2(TAURI / "icons/icon.icns", res)
    shutil.copy2(TAURI / "icons/Assets.car", res)
    # The permission texts come from the shipped app's file, so they stay the same.
    info = plistlib.loads((TAURI / "Info.plist").read_bytes()) | {
        "CFBundleName": NAME,
        "CFBundleDisplayName": NAME,
        "CFBundleExecutable": NAME,
        "CFBundleIdentifier": "com.zwork.desktop.test",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleIconFile": "icon.icns",
        "LSMinimumSystemVersion": "12.0",
        "LSApplicationCategoryType": "public.app-category.productivity",
        "NSHighResolutionCapable": True,
    }
    plist = app / "Contents/Info.plist"
    plist.write_bytes(plistlib.dumps(info))
    subprocess.run(["plutil", "-lint", plist], check=True)
    assert "NSMicrophoneUsageDescription" in info
    wanted += [plist, res / "icon.icns", res / "Assets.car"]

for f in wanted:
    assert f.stat().st_size > 0, f"empty: {f}"
assert any((res / "zWork-Skills").rglob("SKILL.md")), "no skills in the package"
assert not list(app.rglob("zwork-backend*")), "that name belongs to the shipped app"

if MAC:
    # An ad-hoc seal: no certificate, no account. Without it macOS calls a
    # downloaded copy "damaged" and offers no way to open it by clicking.
    for part in (bin_dir / "rwork-backend", app):  # inside first
        subprocess.run(["codesign", "--force", "--sign", "-", part], check=True)
    # ditto keeps the seal and the "can be run" bits, which a plain CI artifact drops.
    archive = dist / f"{NAME.replace(' ', '-')}.zip"
    subprocess.run(["ditto", "-c", "-k", "--keepParent", app, archive], check=True)
    with tempfile.TemporaryDirectory() as tmp:  # check what people will unpack
        subprocess.run(["ditto", "-x", "-k", archive, tmp], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", "--verbose=2", Path(tmp) / app.name], check=True)
for f in sorted(app.rglob("*")):
    if f.is_file() and "zWork-Skills" not in f.parts:
        print(f"{f.stat().st_size:>12,}  {f.relative_to(dist)}")
print(f"{sum(f.stat().st_size for f in app.rglob('*') if f.is_file()):>12,}  total")
