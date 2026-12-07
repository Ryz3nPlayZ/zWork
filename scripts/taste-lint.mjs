#!/usr/bin/env node
// Taste lint: catches the UI mistakes that keep coming back in review, on the
// lines a change adds (old code is left alone, so this never blocks on history).
// The full rules and the reasons are in .claude/skills/zwork-taste/SKILL.md.
//
//   node scripts/taste-lint.mjs            # compare with origin/main
//   TASTE_BASE=origin/site/redesign node scripts/taste-lint.mjs
//
// A line can opt out with a trailing comment saying why:  // taste-ok: brand color
import { execFileSync } from "node:child_process";

const RULES = [
  {
    id: "transition-all",
    level: "error",
    test: /\btransition-all\b|transition:\s*all\b/,
    why: "Name what moves (transition-[opacity,transform]); `all` also animates layout and colors you didn't mean to.",
  },
  {
    id: "linear-ease",
    level: "error",
    // Spinners and shimmers loop forever and may be linear; UI movement may not.
    test: /\bease-linear\b|transition(-timing-function)?:[^;]*\blinear\b/,
    skip: /infinite/,
    why: "UI motion uses the house curves: ease-smooth (reveals, layout) or ease-snap (menus, popovers).",
  },
  {
    id: "ease-in-entrance",
    level: "error",
    test: /\bease-in\b(?!-out)/,
    why: "ease-in starts slow, so things feel late to appear. Use ease-smooth or ease-snap (both ease out).",
  },
  {
    id: "raw-color",
    level: "error",
    test: /\b(?:bg|text|border|fill|stroke|from|via|to|ring|outline|decoration|shadow|caret|accent)-\[(?:#|rgb|hsl|oklch)/,
    why: "Use a theme token (paper, ink, line, accent, success...). Raw colors ignore the theme and dark mode.",
  },
  {
    id: "white-black",
    level: "error",
    test: /\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/,
    why: "white and black don't flip in dark mode. Use paper / ink, or the status -fg tokens on a status fill.",
  },
  {
    id: "native-dialog",
    level: "error",
    test: /\bwindow\.(?:confirm|alert|prompt)\(/,
    why: "Native dialogs look foreign and block the app. Use an in-app confirm (see design.md).",
  },
  {
    id: "native-dialog",
    level: "warn",
    test: /(?<![.\w$])(?:confirm|alert)\(/,
    why: "Looks like a native confirm/alert. Use an in-app confirm (see design.md).",
  },
  {
    id: "huge-z-index",
    level: "warn",
    test: /\bz-\[\d{4,}\]|z-index:\s*\d{4,}/,
    why: "Huge z-index values stack up. Use the existing layers (z-10..z-50) or fix the stacking context.",
  },
];

const FILES = /^(?:app\/src\/.*\.(?:tsx|ts|css)|app\/tailwind\.config\.js)$/;
const IGNORE = /\.(?:test|e2e)\.ts$|^app\/src\/components\/BrandLogos\.tsx$|^app\/src\/lib\/themes\//;

const run = (args) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 64 << 20 });
// Paths below are from the repo root, wherever this is run from (npm runs it in app/).
const root = run(["rev-parse", "--show-toplevel"]).trim();
const git = (...args) => run(["-C", root, ...args]);
const baseRef =
  process.env.TASTE_BASE || (process.env.GITHUB_BASE_REF ? `origin/${process.env.GITHUB_BASE_REF}` : "origin/main");
let base;
try {
  base = git("merge-base", baseRef, "HEAD").trim();
} catch {
  console.error(`taste-lint: can't find ${baseRef}. Fetch it (git fetch origin main) or set TASTE_BASE.`);
  process.exit(2);
}

// Working tree vs the merge base: committed and uncommitted changes both count.
const diff = git("diff", "-U0", "--no-color", base, "--", "app/src", "app/tailwind.config.js");
const findings = [];
let file = null;
let line = 0;
for (const raw of diff.split("\n")) {
  if (raw.startsWith("+++ ")) {
    const path = raw.slice(4).replace(/^b\//, "");
    file = FILES.test(path) && !IGNORE.test(path) ? path : null;
    continue;
  }
  const hunk = raw.match(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
  if (hunk) {
    line = Number(hunk[1]);
    continue;
  }
  if (!file || !raw.startsWith("+") || raw.startsWith("+++")) continue;
  const text = raw.slice(1);
  if (!/taste-ok:/.test(text)) {
    for (const rule of RULES) {
      if (rule.test.test(text) && !(rule.skip && rule.skip.test(text))) {
        findings.push({ file, line, rule, text: text.trim() });
      }
    }
  }
  line++;
}

const inCI = !!process.env.GITHUB_ACTIONS;
for (const f of findings) {
  const msg = `${f.rule.id}: ${f.rule.why}`;
  if (inCI) console.log(`::${f.rule.level === "error" ? "error" : "warning"} file=${f.file},line=${f.line}::${msg}`);
  console.log(`${f.file}:${f.line}  ${f.rule.level.toUpperCase()}  ${msg}\n    ${f.text.slice(0, 160)}`);
}
const errors = findings.filter((f) => f.rule.level === "error").length;
console.log(
  findings.length
    ? `\ntaste-lint: ${errors} error(s), ${findings.length - errors} warning(s) on lines changed since ${baseRef}.`
    : `taste-lint: no problems on lines changed since ${baseRef}.`,
);
process.exit(errors ? 1 : 0);
