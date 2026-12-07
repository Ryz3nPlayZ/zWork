---
name: zwork-taste
description: zWork's UI taste rules - motion curves and timing, nested corner radii, color contrast, hue spacing on the color wheel, tokens, states, overlays and copy. Load before writing or reviewing any UI in app/src, and check the result against the checklist at the end before handing it back.
---

# zWork taste rules

These are the corrections the owner kept making by hand ("this should ease in
on a bezier", "the inner radius ignores the padding", "these colors fail
contrast", "check the rotation on the color wheel"). Apply them without being
asked. `design.md` is the design system; this file is how to execute it well.

The direction is fixed: modern-minimal, warm Parchment, calm. Function carries
the page. No gradients, glows, emoji or decoration that doesn't do a job.

## 1. Motion

Use the named curves in `tailwind.config.js` (also `index.css`):

| Curve | Value | Use for |
| --- | --- | --- |
| `ease-smooth` | `cubic-bezier(0.22, 1, 0.36, 1)` | reveals, expanding panels, layout shifts, page content |
| `ease-snap` | `cubic-bezier(.32, .72, 0, 1)` | menus, popovers, sheets, the hover highlight (`GlideGroup`) |
| `ease-out` | Tailwind default | tiny color/opacity fades only |

Durations:

| What | Duration |
| --- | --- |
| Press (`press` class) | 120ms |
| Hover color/background | 140ms |
| Tooltip, small fade | 150-180ms |
| Menu / popover in (`animate-menu-in`) | 180-260ms |
| Panel, accordion, reveal | 280-400ms |
| Big layout move (landing → chat) | 400-500ms, never more |

Rules:
- Something appearing eases **out** (fast start, soft landing). Never `ease-in`
  on an entrance: it feels late. Exits are ~30% shorter than entrances.
- Never `linear` for UI movement. Linear is only for things that loop forever
  (spinners, shimmer).
- Animate `transform` and `opacity` (and `filter` for the menu blur). Don't
  animate `width`, `height`, `top`, `left` or `margin` unless there is no other
  way; if you must animate height, use the `grid-template-rows: 0fr → 1fr`
  trick or the existing `max-height` pattern in `Message.tsx`.
- Name the properties: `transition-[opacity,transform]`, never `transition-all`.
- Menus scale from the side they hang from: add `origin-top-left`,
  `origin-bottom-right`, etc.
- Respect reduced motion: `motion-reduce:transition-none` /
  `motion-reduce:animate-none` on anything that moves more than a fade.
- No scroll-triggered animation, no bounce/overshoot on app UI, no staggered
  list entrances longer than 200ms total.

## 2. Shape: nested corners

When a rounded thing sits inside another rounded thing, the corners must be
concentric: **inner radius = outer radius − gap** (the padding between the two
edges). Equal radii inside each other look pinched.

Tailwind radii: `rounded-md` 6px, `rounded-lg` 8px, `rounded-xl` 12px,
`rounded-xxl` 20px, `rounded-2xl` 16px, `rounded-3xl` 24px.

| Outer | Gap (padding) | Inner |
| --- | --- | --- |
| `rounded-2xl` (16) | `p-1` (4) | `rounded-xl` (12) |
| `rounded-2xl` (16) | `p-2` (8) | `rounded-lg` (8) |
| `rounded-xl` (12) | `p-1` (4) | `rounded-lg` (8) |
| `rounded-xl` (12) | `p-1.5` (6) | `rounded-md` (6) |
| `rounded-lg` (8) | `p-0.5` (2) | `rounded-md` (6) |
| `rounded-3xl` (24) | `p-2` (8) | `rounded-2xl` (16) |

If the result isn't on the scale, use an exact value (`rounded-[10px]`). If the
gap is as big as the outer radius or more, the inner element is free to use its
own radius. A pill (`rounded-full`) inside a pill stays `rounded-full`.

Cards are `rounded-2xl border border-line bg-paper-raised` (design.md). Borders
are hairlines from `line`/`line-soft`/`line-strong`, never darker ink.

## 3. Color

**Tokens only.** Every color is a token so all color schemes and dark mode
work: `paper*`, `ink*`, `line*`, `accent`, `success`, `warning`, `error`,
`info` and their `-fg` partners. No `#hex`, `rgb()` or `text-white`/`bg-black`
in components. Primary buttons are `bg-ink text-paper`.

**Contrast (WCAG 2.2 AA)**, in light and dark:
- Body text and anything you must read: **4.5:1**.
- Large text (18px+, or 14px+ bold), icons that carry meaning, focus rings,
  input borders, chart marks: **3:1**.
- `ink-faint` is for hints and placeholders only, never for content you need.
- Status colors used as text (`text-warning`, `text-error`) need 4.5:1 on the
  surface; if they don't make it, use `text-ink` with a status icon or a tinted
  background (`bg-warning/10`) instead of tinted text.
- Text on a status fill uses its `-fg` token.
- Check: `npm test` checks every theme's token pairs (a ratchet:
  `app/src/lib/themes/contrast-baseline.json` lists today's known gaps). For a
  one-off pair, use `contrast()` from `app/src/lib/themes/custom.ts`.
- Opacity tricks (`text-ink/60`) change contrast: compute the blended color.

**Hue rotation.** Think in OKLCH, not HSL: equal steps in OKLCH hue look equal.
- Status colors (success, warning, error, info) stay **at least 30° apart** in
  OKLCH hue, so they read as different colors, and the accent stays clear of
  `error` so a primary action never looks like a danger.
- Deriving colors for a new theme or a chart: keep lightness and chroma about
  the same and rotate hue. Analogous ±30°, triadic 120°, complementary 180°.
  For N chart series, space them 360°/N apart, then nudge for contrast.
- Dark mode is not inverted light mode: lower chroma, raise lightness of status
  colors until they pass as text, keep surfaces warm-neutral (never pure black).
- Never rely on color alone: pair it with an icon, a label or a position.

## 4. Type, layout, spacing

- Type scale and spacing from `design.md`; sizes in px as written there
  (`text-[13px]`). Sentence case everywhere.
- Numbers that change or line up get `tabular-nums`.
- Headings that may wrap get `text-balance`; long names `truncate` with a
  `title` showing the full text. In flex rows, the shrinking child needs `min-w-0`.
- 4px grid. Related things closer than unrelated things.
- No horizontal page scroll at any window width the app allows; long URLs,
  code and tables scroll inside their own box.

## 5. States and interaction

Every interactive element has: hover, `focus-visible` (`ring-focus`), active
(`press`), disabled (`opacity-40 cursor-not-allowed`) and, if it waits,
loading (spinner, not skeleton). Icon-only buttons have an `aria-label` and a
tooltip. Click targets are at least 32×32 (24×24 is the WCAG floor).

Keyboard: everything reachable by Tab in a sensible order; Esc closes the
top-most overlay and focus returns to what opened it; Enter submits, Shift+Enter
adds a line in the composer.

Silent success: no toasts for routine actions. Destructive actions go through
`useConfirm()`; cheap dismissals get an inline Undo for 5s.

## 6. Overlays

- Menus and popovers must stay fully on screen: use `menuPlacement()` from
  `app/src/lib/menu.ts` to flip up/down and cap `max-height`; scroll inside the
  menu when it's taller than the room.
- They must work at the top of the window, the bottom, and in a short window
  (~560px tall). The e2e suite checks the model menu; add your menu to it.
- Layers: dropdowns `z-40`, modals `z-50`. No `z-[9999]`.
- Clicking outside closes, without also triggering what was under the click.

## 7. Copy

The audience is not technical. Plain verbs on buttons ("Save", "Connect
Gmail"), no jargon ("sidecar", "SSE", "token"), no "Error:" prefixes: say what
happened and what to do. Never call zWork a developer tool.

## Checklist before handing back UI

- [ ] Only tokens; looked at it in light and dark.
- [ ] Every transition names its properties and uses `ease-smooth`/`ease-snap`.
- [ ] Nested corners follow inner = outer − gap.
- [ ] Text passes 4.5:1, UI parts 3:1; status colors not used as low-contrast text.
- [ ] Hover, focus-visible, active, disabled, loading all exist.
- [ ] Menus stay on screen in a short window and near the edges.
- [ ] Long text, empty state, one item, many items, slow and offline backend.
- [ ] `npm test`, `npm run taste-lint`, and an e2e flow with screenshots (see the `zwork-verify` skill).

## Sources

Adapted for zWork from: Anthropic's `frontend-design` skill (intentional,
non-generic visual choices), Vercel's Web Interface Guidelines (vendored in
`.claude/skills/web-interface-guidelines`, MIT), the `impeccable` design skill
(Apache-2.0; ideas only, no text copied), the `ui-ux-pro-max` checklist already
in `zWork-Skills/uiux-pro-max`, and WCAG 2.2.
