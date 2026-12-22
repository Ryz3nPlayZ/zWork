// Copies the repo-root zWork-Skills tree into app/src-tauri/zWork-Skills so
// Tauri bundles it as a resource (`resources: ["zWork-Skills/**"]` in
// tauri.conf.json). Resource globs are resolved relative to src-tauri, and
// parent-dir globs are unreliable across Tauri versions, so we stage the copy
// here instead. Idempotent — safe to run from both `npm run dev` and
// `npm run build`. The staged dirs are gitignored (generated artifacts).
//
// On macOS it also builds the zWork Desktop Control helper (see below).
//
// Run from app/:  node ../scripts/prepare-bundle.cjs
const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');

const repoRoot = path.resolve(__dirname, '..');
const appDir = path.join(repoRoot, 'app');

// ---------- patch-package (durable dep patches) ----------
// Reapply patches in app/patches/ before every dev/build. Belt-and-suspenders
// alongside the `postinstall` hook in app/package.json — guarantees fixes ship
// even if a CI environment skips lifecycle hooks. Idempotent and silent on
// success; warns loudly if a patch fails so it can't fail quietly in a release.
// Currently patches: mdast-util-gfm-autolink-literal (drops a regex lookbehind
// that crashes old-macOS WebKit / Tauri WebView on the chat route).
const patchesDir = path.join(appDir, 'patches');
if (fs.existsSync(patchesDir) && fs.existsSync(path.join(appDir, 'node_modules', '.bin', 'patch-package'))) {
  try {
    // On Windows the runnable shim is patch-package.cmd, and .cmd needs a shell.
    const win = process.platform === 'win32';
    execFileSync(path.join(appDir, 'node_modules', '.bin', win ? 'patch-package.cmd' : 'patch-package'), [], {
      cwd: appDir,
      stdio: 'inherit',
      shell: win,
    });
    console.log('[prepare-bundle] applied patch-package patches');
  } catch (e) {
    console.warn('[prepare-bundle] WARNING: patch-package failed —', e.message);
  }
}

// ---------- zWork-Skills ----------
const src = path.join(repoRoot, 'zWork-Skills');
const dst = path.join(repoRoot, 'app', 'src-tauri', 'zWork-Skills');

function copyDir(s, d) {
  fs.mkdirSync(d, { recursive: true });
  for (const entry of fs.readdirSync(s, { withFileTypes: true })) {
    const sp = path.join(s, entry.name);
    const dp = path.join(d, entry.name);
    if (entry.isDirectory()) {
      copyDir(sp, dp);
    } else if (entry.isSymbolicLink()) {
      // Preserve symlinks verbatim (some skills symlink shared assets).
      try { fs.symlinkSync(fs.readlinkSync(sp), dp); } catch { fs.copyFileSync(sp, dp); }
    } else if (entry.isFile()) {
      fs.copyFileSync(sp, dp);
    }
  }
}

if (!fs.existsSync(src)) {
  console.warn('[prepare-bundle] zWork-Skills not found at', src, '— skipping (skills will be absent from the bundle)');
} else {
  fs.rmSync(dst, { recursive: true, force: true });
  copyDir(src, dst);
  console.log('[prepare-bundle] staged zWork-Skills ->', path.relative(repoRoot, dst));
}

// ---------- zWork Desktop Control (macOS) ----------
// Builds the helper app that lets zWork see and use other apps, and that
// tauri.macos.conf.json places at zWork.app/Contents/Helpers/CuaDriver.app.
// See scripts/build-desktop-helper.sh and docs/DESKTOP_CONTROL_MACOS.md.
//
// The old ~/Applications/CuaDriver.app self-install is gone: one helper, one
// permission identity, nothing installed outside zWork.app.
//
// If the build fails (offline first run, say) we leave an empty folder so
// Tauri's copy step still works; zWork then says desktop control isn't part of
// this build. ZWORK_STRICT_DRIVER=1 (release CI) turns that into a failure.
fs.rmSync(path.join(repoRoot, 'app', 'src-tauri', 'CuaDriver.app'), { recursive: true, force: true });

if (process.platform === 'darwin') {
  const helperDir = path.join(repoRoot, 'app', 'src-tauri', 'helpers');
  const helperApp = path.join(helperDir, 'CuaDriver.app');
  try {
    execFileSync('bash', [path.join(repoRoot, 'scripts', 'build-desktop-helper.sh'), helperDir], {
      stdio: 'inherit',
    });
  } catch (e) {
    if (process.env.ZWORK_STRICT_DRIVER === '1') {
      console.error('[prepare-bundle] ZWORK_STRICT_DRIVER=1 and the desktop-control helper did not build:', e.message);
      process.exit(1);
    }
    console.warn('[prepare-bundle] WARNING: desktop-control helper did not build; this build will not control other apps.', e.message);
    fs.mkdirSync(helperApp, { recursive: true });
  }
  if (process.env.ZWORK_STRICT_DRIVER === '1' &&
      !fs.existsSync(path.join(helperApp, 'Contents', 'MacOS', 'cua-driver'))) {
    console.error('[prepare-bundle] ZWORK_STRICT_DRIVER=1 but', helperApp, 'has no driver inside');
    process.exit(1);
  }
}
