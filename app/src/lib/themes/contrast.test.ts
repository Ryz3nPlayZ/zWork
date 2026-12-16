// Color checks for every theme: readable text (WCAG contrast) and status
// colors that sit far enough apart on the color wheel to tell apart.
//
// Ratchet: problems that already existed when this test landed are listed in
// contrast-baseline.json and only reported. A NEW problem (a new theme, or a
// token edit that makes a pair worse) fails the test. When you fix a listed
// problem, the test fails too, so the baseline shrinks: run
//   UPDATE_BASELINE=1 npx vitest run src/lib/themes/contrast.test.ts
// and commit the smaller file.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { COLOR_SCHEMES, type TokenSet } from "./presets";
import { contrast, tokensFromColors } from "./custom";

type Rgb = [number, number, number];
const rgb = (t: string): Rgb => t.trim().split(/\s+/).map(Number) as Rgb;

/** WCAG 2.2 AA: 4.5 for body text, 3 for large text, icons and UI parts. */
const TEXT = 4.5;
const UI = 3;
/** Status colors closer than this on the OKLCH hue wheel read as the same color. */
const MIN_STATUS_HUE_GAP = 30;

type K = keyof TokenSet;
const SURFACES: K[] = ["paper", "paperRaised", "paperSunken", "paperSidebar"];
const PAIRS: Array<[fg: K, bg: K, min: number, why: string]> = [
  ...(["ink", "inkSoft", "inkMuted"] as K[]).flatMap((fg) =>
    SURFACES.map((bg) => [fg, bg, TEXT, "body text"] as [K, K, number, string]),
  ),
  ["inkFaint", "paper", UI, "hints and placeholders"],
  ["accent", "paper", UI, "accent controls and focus rings"],
  // Status colors are used as text (text-warning in the offline banner, text-error in alerts).
  ["success", "paper", TEXT, "status text"],
  ["warning", "paper", TEXT, "status text"],
  ["error", "paper", TEXT, "status text"],
  ["info", "paper", TEXT, "status text"],
  // ...and as fills with their -fg color on top (badges, toasts, buttons).
  ["successFg", "success", TEXT, "text on a status fill"],
  ["warningFg", "warning", TEXT, "text on a status fill"],
  ["errorFg", "error", TEXT, "text on a status fill"],
  ["infoFg", "info", TEXT, "text on a status fill"],
];

/** sRGB → OKLCH hue in degrees (Björn Ottosson's OKLab). */
function okHue([r, g, b]: Rgb): { hue: number; chroma: number } {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [R, G, B] = [lin(r), lin(g), lin(b)];
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
  const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
  const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const Bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return { hue: ((Math.atan2(Bb, A) * 180) / Math.PI + 360) % 360, chroma: Math.hypot(A, Bb) };
}

const hueGap = (a: number, b: number) => {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
};

function problems(): Map<string, string> {
  const found = new Map<string, string>();
  for (const scheme of COLOR_SCHEMES) {
    for (const [mode, tokens] of Object.entries(scheme.variants) as Array<[string, TokenSet | undefined]>) {
      if (!tokens) continue;
      const where = `${scheme.id}/${mode}`;
      for (const [fg, bg, min, why] of PAIRS) {
        const ratio = contrast(rgb(tokens[fg]), rgb(tokens[bg]));
        if (ratio < min) {
          found.set(`${where}: ${fg} on ${bg}`, `${ratio.toFixed(2)}:1, needs ${min}:1 for ${why}`);
        }
      }
      const status: K[] = ["success", "warning", "error", "info"];
      for (let i = 0; i < status.length; i++) {
        for (let j = i + 1; j < status.length; j++) {
          const a = okHue(rgb(tokens[status[i]!]));
          const b = okHue(rgb(tokens[status[j]!]));
          // Near-gray colors have no meaningful hue; contrast covers them.
          if (a.chroma < 0.04 || b.chroma < 0.04) continue;
          const gap = hueGap(a.hue, b.hue);
          if (gap < MIN_STATUS_HUE_GAP) {
            found.set(
              `${where}: ${status[i]} vs ${status[j]} hue`,
              `${gap.toFixed(0)}° apart on the OKLCH wheel, needs ${MIN_STATUS_HUE_GAP}°`,
            );
          }
        }
      }
    }
  }
  return found;
}

const baselinePath = fileURLToPath(new URL("./contrast-baseline.json", import.meta.url));

describe("theme colors", () => {
  it("adds no new contrast or hue problems (see contrast-baseline.json)", () => {
    const found = problems();
    if (process.env.UPDATE_BASELINE) {
      writeFileSync(baselinePath, JSON.stringify([...found.keys()].sort(), null, 2) + "\n");
    }
    const baseline = new Set<string>(JSON.parse(readFileSync(baselinePath, "utf8")));
    const added = [...found].filter(([k]) => !baseline.has(k)).map(([k, v]) => `${k} (${v})`);
    const fixed = [...baseline].filter((k) => !found.has(k));
    expect(added, "New color problems. Fix the tokens, or explain in the PR why the baseline grows.").toEqual([]);
    expect(fixed, "These are fixed now. Run with UPDATE_BASELINE=1 to shrink the baseline.").toEqual([]);
  });

  it("keeps danger buttons readable: ink on the red tint (Page.tsx Button variant danger)", () => {
    // bg-error/10 at rest, bg-error/15 on hover, on any surface a button sits on.
    const mix = (fg: Rgb, bg: Rgb, k: number) => fg.map((v, i) => Math.round(v * k + bg[i]! * (1 - k))) as Rgb;
    const low: string[] = [];
    for (const scheme of COLOR_SCHEMES) {
      for (const [mode, tokens] of Object.entries(scheme.variants) as Array<[string, TokenSet | undefined]>) {
        if (!tokens) continue;
        for (const bg of SURFACES) {
          for (const k of [0.1, 0.15]) {
            const ratio = contrast(rgb(tokens.ink), mix(rgb(tokens.error), rgb(tokens[bg]), k));
            if (ratio < TEXT) low.push(`${scheme.id}/${mode} on ${bg} at ${k}: ${ratio.toFixed(2)}:1`);
          }
        }
      }
    }
    expect(low).toEqual([]);
  });

  it("keeps secondary text (ink-muted) readable on every surface in every theme", () => {
    // Card blurbs, list subtitles and settings hints are ink-muted on paper-raised
    // and the other surfaces; held to AA outright, with no baseline.
    const low: string[] = [];
    for (const scheme of COLOR_SCHEMES) {
      for (const [mode, tokens] of Object.entries(scheme.variants) as Array<[string, TokenSet | undefined]>) {
        if (!tokens) continue;
        for (const bg of SURFACES) {
          const ratio = contrast(rgb(tokens.inkMuted), rgb(tokens[bg]));
          if (ratio < TEXT) low.push(`${scheme.id}/${mode} inkMuted on ${bg}: ${ratio.toFixed(2)}:1`);
        }
      }
    }
    expect(low).toEqual([]);
  });

  it("keeps secondary text readable in custom themes", () => {
    const picks = [
      { accent: "#2f6fde", surface: "#ffffff", text: "#767676" },
      { accent: "#2f6fde", surface: "#f4efe2", text: "#3a3a3a" },
      { accent: "#e0a030", surface: "#1e1e1e", text: "#8a8a8a" },
      { accent: "#e0a030", surface: "#20242c", text: "#e6e6e6" },
    ];
    for (const colors of picks) {
      const tokens = tokensFromColors(colors);
      for (const bg of SURFACES) {
        expect(contrast(rgb(tokens.inkMuted), rgb(tokens[bg])), `${colors.surface} ${bg}`).toBeGreaterThanOrEqual(TEXT);
      }
    }
  });

  it("keeps the default Parchment theme's main text readable", () => {
    // The default theme is what nearly everyone sees, so its core text pairs
    // are held to AA outright, with no baseline.
    const parchment = COLOR_SCHEMES.find((s) => s.id === "parchment")!;
    for (const tokens of Object.values(parchment.variants)) {
      if (!tokens) continue;
      for (const bg of SURFACES) {
        expect(contrast(rgb(tokens.ink), rgb(tokens[bg]))).toBeGreaterThanOrEqual(TEXT);
        expect(contrast(rgb(tokens.inkSoft), rgb(tokens[bg]))).toBeGreaterThanOrEqual(TEXT);
      }
    }
  });
});
