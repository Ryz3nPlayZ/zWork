---
name: web-interface-guidelines
description: Vercel's Web Interface Guidelines (accessibility, focus, forms, animation, typography, content, performance, dark mode, copy) for reviewing or polishing zWork UI. Load for a broad UI review or audit; for zWork-specific rules load zwork-taste first, which wins where the two differ.
---

# Web Interface Guidelines (vendored)

A broad, well-known checklist for interface quality. Use it to review files
or a diff, in addition to `zwork-taste`.

1. Read [references/command.md](references/command.md). Read it from this
   folder; don't fetch rules from the network.
2. Check the files or diff you were asked to review against every rule.
   Where `command.md` says `$ARGUMENTS`, that means those files.
3. Report findings as `file:line  rule  fix`, most serious first.

## zWork differences

`zwork-taste` and `design.md` win where they disagree:
- Easing: use `ease-smooth` / `ease-snap`, not generic `ease-out`.
- zWork is a desktop app (Tauri). Rules about Next.js, SSR hydration, URLs as
  state, images with `priority`, and mobile safe areas mostly don't apply;
  skip them unless the code is the web build or the landing site.
- Loading states are spinners, not skeletons (design.md).

## Source and license

Snapshot of `command.md` from vercel-labs/web-interface-guidelines, pinned
to commit `434b7f91364665f2f733b310ec54809bf8f37937`
(SHA-256 `d246b026f4f29b5823a9cc857f9edf3d2507002e055e32040cadeaf3b38e0234`).
MIT License, Copyright (c) 2025 Vercel Labs: see
[references/LICENSE](references/LICENSE).

To update: download `command.md` at a newer commit of that repository, review
the diff, then update the commit and SHA-256 above
(`shasum -a 256 references/command.md`).
