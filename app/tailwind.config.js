/** @type {import('tailwindcss').Config} */
export default {
  darkMode: "class",
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        // All colors resolve to CSS variables so we can swap them per-theme.
        ink: {
          DEFAULT: "rgb(var(--ink) / <alpha-value>)",
          soft: "rgb(var(--ink-soft) / <alpha-value>)",
          muted: "rgb(var(--ink-muted) / <alpha-value>)",
          faint: "rgb(var(--ink-faint) / <alpha-value>)",
        },
        paper: {
          DEFAULT: "rgb(var(--paper) / <alpha-value>)",
          soft: "rgb(var(--paper-soft) / <alpha-value>)",
          raised: "rgb(var(--paper-raised) / <alpha-value>)",
          sunken: "rgb(var(--paper-sunken) / <alpha-value>)",
          sidebar: "rgb(var(--paper-sidebar) / <alpha-value>)",
        },
        line: {
          DEFAULT: "rgb(var(--line) / <alpha-value>)",
          soft: "rgb(var(--line-soft) / <alpha-value>)",
          strong: "rgb(var(--line-strong) / <alpha-value>)",
        },
        accent: {
          DEFAULT: "rgb(var(--accent) / <alpha-value>)",
        },
        // Alpha-overlay border colors (OpenCode v2 pattern). The RGB is black
        // in light mode / white in dark (see --border-overlay in index.css);
        // alpha is applied per-class. Use via border-edge / border-edge-strong
        // / border-edge-muted instead of border-line for surfaces that should
        // feel soft rather than rigid.
        edge: {
          DEFAULT: "rgb(var(--border-overlay) / 0.10)",
          strong: "rgb(var(--border-overlay) / 0.20)",
          muted: "rgb(var(--border-overlay) / 0.06)",
        },
        // The dimmed backdrop behind a dialog. Dark in every theme on purpose,
        // so it doesn't flip like ink and paper do.
        scrim: "rgb(0 0 0 / <alpha-value>)",
        // One hover and one selected fill for every row, item and card: an
        // overlay of the text colour, so dark themes lighten and light themes darken.
        state: {
          hover: "rgb(var(--ink) / 0.06)",
          selected: "rgb(var(--ink) / 0.1)",
        },
        // Series colours for charts and calendar blocks (index.css). Marks only,
        // never text: text on or beside them stays ink.
        chart: {
          1: "rgb(var(--chart-1) / <alpha-value>)",
          2: "rgb(var(--chart-2) / <alpha-value>)",
          3: "rgb(var(--chart-3) / <alpha-value>)",
          4: "rgb(var(--chart-4) / <alpha-value>)",
          5: "rgb(var(--chart-5) / <alpha-value>)",
        },
        success: {
          DEFAULT: "rgb(var(--success) / <alpha-value>)",
          fg: "rgb(var(--success-fg) / <alpha-value>)",
        },
        warning: {
          DEFAULT: "rgb(var(--warning) / <alpha-value>)",
          fg: "rgb(var(--warning-fg) / <alpha-value>)",
        },
        error: {
          DEFAULT: "rgb(var(--error) / <alpha-value>)",
          fg: "rgb(var(--error-fg) / <alpha-value>)",
        },
        info: {
          DEFAULT: "rgb(var(--info) / <alpha-value>)",
          fg: "rgb(var(--info-fg) / <alpha-value>)",
        },
      },
      fontFamily: {
        // "Inter Variable" is bundled via @fontsource-variable/inter (see
        // index.css) so macOS/Windows/Linux all render identical metrics.
        // The rest of the stack is a fallback for font-load failure only.
        sans: [
          "'Inter Variable'",
          "Inter",
          "ui-sans-serif",
          "-apple-system",
          "BlinkMacSystemFont",
          "Segoe UI",
          "system-ui",
          "sans-serif",
        ],
        serif: [
          "'Instrument Serif'",
          "ui-serif",
          "Georgia",
          "Iowan Old Style",
          "Times New Roman",
          "serif",
        ],
      },
      boxShadow: {
        chat: "0 1px 2px rgb(var(--shadow) / 0.04), 0 8px 24px rgb(var(--shadow) / 0.06)",
        pop:  "0 1px 2px rgb(var(--shadow) / 0.05), 0 12px 32px rgb(var(--shadow) / 0.10)",
        // Soft floating elevation — layered (contact → ambient), pools below.
        // Pairs with the .hairline class on borderless surfaces.
        lift: "var(--shadow-lift)",
      },
      borderRadius: {
        xxl: "1.25rem",
      },
      keyframes: {
        "fade-in": {
          "0%": { opacity: "0", transform: "translateY(2px)" },
          "100%": { opacity: "1", transform: "translateY(0)" },
        },
        // Menus and popovers: come into focus from a soft blur, like the
        // highlight inside them. Pair with an origin-* class on the side the
        // menu hangs from.
        "menu-in": {
          "0%": { opacity: "0", transform: "scale(.97)", filter: "blur(5px)" },
          "100%": { opacity: "1", transform: "none", filter: "blur(0)" },
        },
        // A group chat message settling in as it arrives: the only motion in the thread.
        "bubble-in": {
          "0%": { opacity: "0", transform: "translateY(4px) scale(.985)" },
          "100%": { opacity: "1", transform: "none" },
        },
        // The three dots in a member's "replying" bubble: a soft breath, only while they reply.
        typing: {
          "0%, 100%": { opacity: ".3" },
          "40%": { opacity: "1" },
        },
        // Quick control's pointer: the ring settles onto the element it points at.
        "ring-in": {
          "0%": { opacity: "0", transform: "scale(1.35)" },
          "100%": { opacity: "1", transform: "none" },
        },
        shimmer: {
          "0%":   { "background-position": "200% 0" },
          "100%": { "background-position": "-200% 0" },
        },
        "logo-spin": {
          "0%":   { transform: "rotate(0deg)" },
          "100%": { transform: "rotate(360deg)" },
        },
        "logo-spin-hover": {
          "0%":   { transform: "rotate(0deg) scale(1)" },
          "100%": { transform: "rotate(360deg) scale(1.08)" },
        },
      },
      // The house curves (already used across the app), by name. Taste rules:
      // .claude/skills/zwork-taste/SKILL.md.
      //   ease-smooth: reveals, layout, panels (long, soft landing)
      //   ease-snap:   menus, popovers, sheets (quick start, settles)
      transitionTimingFunction: {
        smooth: "cubic-bezier(0.22, 1, 0.36, 1)",
        snap: "cubic-bezier(.32, .72, 0, 1)",
      },
      animation: {
        "fade-in": "fade-in 180ms ease-out both",
        "fold-in": "fade-in 300ms cubic-bezier(0.22,1,0.36,1) both",
        "menu-in": "menu-in 260ms cubic-bezier(.32,.72,0,1) both",
        "bubble-in": "bubble-in 240ms cubic-bezier(0.22, 1, 0.36, 1) both",
        typing: "typing 1.2s ease-in-out infinite",
        "ring-in": "ring-in 380ms cubic-bezier(0.22, 1, 0.36, 1) both",
        shimmer:   "shimmer 2.2s linear infinite",
        "logo-spin": "logo-spin 60s linear infinite",
      },
    },
  },
  plugins: [],
};
