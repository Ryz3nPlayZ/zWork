import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { Check, Code2, Copy, Loader2, Workflow } from "lucide-react";
import { IconButton } from "./IconButton";
import { parseChartSpec } from "./finance/chartSpec";
import { useResolvedTheme } from "../lib/theme";
import { UiBlock } from "./UiBlock";

// recharts is heavy; load it only when a reply actually contains a chart.
const ChartBlock = lazy(() => import("./finance/ChartBlock").then((m) => ({ default: m.ChartBlock })));

export type VisualLang = "chart" | "mermaid" | "ui";
export const isVisualLang = (l: string): l is VisualLang => l === "chart" || l === "mermaid" || l === "ui";

/** A ```chart, ```mermaid or ```ui block in a reply. `open` means its closing fence hasn't streamed in yet. */
export function Visual({ lang, code, open }: { lang: VisualLang; code: string; open?: boolean }) {
  if (lang === "ui") return <UiBlock code={code} open={open} />; // draws line by line, so no placeholder
  if (open) return <VisualPlaceholder lang={lang} />;
  if (lang === "mermaid") return <Diagram code={code} />;
  const spec = parseChartSpec(code);
  if (!spec) return <VisualError what="chart" code={code} />;
  return (
    <Suspense fallback={<VisualPlaceholder lang="chart" />}>
      <ChartBlock spec={spec} />
    </Suspense>
  );
}

export function VisualPlaceholder({ lang }: { lang: "chart" | "mermaid" }) {
  return (
    <div data-kind="visual-placeholder" className="my-3 flex h-24 items-center justify-center gap-2 rounded-xl border border-dashed border-line text-[12.5px] text-ink-muted">
      <Loader2 aria-hidden className="h-3.5 w-3.5 animate-spin motion-reduce:animate-none" />
      {lang === "chart" ? "Drawing the chart…" : "Drawing the diagram…"}
    </div>
  );
}

/** A block the model got wrong: say so quietly and keep its source, so nothing in the reply is lost. */
function VisualError({ what, code }: { what: "chart" | "diagram"; code: string }) {
  return (
    <figure data-kind={`${what}-error`} className="my-3 rounded-xl border border-line px-4 py-3">
      <figcaption className="text-[12.5px] text-ink-muted">Couldn't draw this {what}.</figcaption>
      <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words font-mono text-[12px] leading-relaxed text-ink-soft">{code}</pre>
    </figure>
  );
}

/** Splits streamed text so ```chart, ```mermaid and ```ui blocks can be drawn (or held behind a placeholder) mid-stream. */
export type Segment = { kind: "text"; text: string } | { kind: "visual"; lang: VisualLang; code: string; open: boolean };
export function splitVisuals(text: string): Segment[] {
  const out: Segment[] = [];
  const re = /^ {0,3}```(chart|mermaid|ui)[ \t]*\n([\s\S]*?)(?:^ {0,3}```[ \t]*$|(?![\s\S]))/gm;
  let last = 0;
  for (const m of text.matchAll(re)) {
    const idx = m.index ?? 0;
    if (idx > last) out.push({ kind: "text", text: text.slice(last, idx) });
    const open = !/```[ \t]*$/.test(m[0].slice(m[0].indexOf("\n")));
    out.push({ kind: "visual", lang: m[1] as VisualLang, code: m[2].replace(/\n$/, ""), open });
    last = idx + m[0].length;
  }
  // A fence still being typed ("```cha") shouldn't flash as text either.
  const tail = text.slice(last).replace(/(^|\n) {0,3}```(c(h(a(r(t)?)?)?)?|m(e(r(m(a(i(d)?)?)?)?)?)?|u(i)?)$/, "$1");
  if (tail) out.push({ kind: "text", text: tail });
  return out;
}

// ---- Mermaid, themed from the live tokens ----

let seq = 0;

function tokenHex(style: CSSStyleDeclaration, name: string): string {
  const parts = style.getPropertyValue(name).trim().split(/[\s,]+/).map(Number);
  if (parts.length < 3 || parts.some((n) => Number.isNaN(n))) return "#808080";
  return "#" + parts.slice(0, 3).map((n) => Math.round(n).toString(16).padStart(2, "0")).join("");
}

/** Mermaid's "base" theme with every colour taken from the current scheme: paper surfaces, ink text, hairline strokes. */
function mermaidConfig(dark: boolean) {
  const s = getComputedStyle(document.documentElement);
  const t = (n: string) => tokenHex(s, `--${n}`);
  const paper = t("paper"), raised = t("paper-raised"), sunken = t("paper-sunken"), soft = t("paper-soft");
  const ink = t("ink"), muted = t("ink-muted"), line = t("line"), strong = t("line-strong");
  const chart = [1, 2, 3, 4, 5].map((i) => t(`chart-${i}`));
  const node = dark ? raised : sunken;
  const cScale = Object.fromEntries(
    Array.from({ length: 12 }, (_, i) => [[`cScale${i}`, i % 2 ? soft : node], [`cScaleLabel${i}`, ink], [`cScalePeer${i}`, strong]]).flat(),
  );
  return {
    startOnLoad: false,
    securityLevel: "strict" as const,
    theme: "base" as const,
    fontFamily: getComputedStyle(document.body).fontFamily,
    themeVariables: {
      darkMode: dark,
      background: paper,
      fontFamily: getComputedStyle(document.body).fontFamily,
      fontSize: "13px",
      primaryColor: node, primaryTextColor: ink, primaryBorderColor: strong,
      secondaryColor: soft, secondaryTextColor: ink, secondaryBorderColor: strong,
      tertiaryColor: paper, tertiaryTextColor: ink, tertiaryBorderColor: line,
      mainBkg: node, nodeBorder: strong, nodeTextColor: ink, textColor: ink, titleColor: ink,
      lineColor: muted, arrowheadColor: muted,
      clusterBkg: dark ? sunken : soft, clusterBorder: line,
      edgeLabelBackground: paper, labelBackground: paper,
      noteBkgColor: soft, noteTextColor: ink, noteBorderColor: line,
      actorBkg: node, actorBorder: strong, actorTextColor: ink, actorLineColor: line,
      signalColor: muted, signalTextColor: ink, labelBoxBkgColor: node, labelBoxBorderColor: strong, labelTextColor: ink,
      loopTextColor: ink, activationBkgColor: soft, activationBorderColor: strong, sequenceNumberColor: paper,
      ...cScale,
      ...Object.fromEntries(chart.map((c, i) => [`pie${i + 1}`, c])),
      pieStrokeColor: paper, pieStrokeWidth: "2px", pieOuterStrokeWidth: "0px",
      pieTitleTextColor: ink, pieSectionTextColor: paper, pieLegendTextColor: ink,
      ...Object.fromEntries(chart.map((c, i) => [`git${i}`, c])),
    },
    // House shapes: 8px nodes inside 12px groups, hairline strokes; :::emph is the one place the accent shows.
    themeCSS: `
      .node rect, .node polygon, .node circle, .node path { stroke-width: 1px; }
      .node rect { rx: 8px; ry: 8px; }
      .cluster rect { rx: 12px; ry: 12px; stroke-width: 1px; }
      .cluster-label, .cluster-label span, .cluster-label p { color: ${muted}; fill: ${muted}; font-size: 12px; font-weight: 500; }
      .edgeLabel, .edgeLabel p, .edgeLabel span { color: ${muted}; font-size: 12px; }
      .flowchart-link { stroke-width: 1.25px; }
      .emph > rect, .emph > polygon, .emph > circle, .emph > path { fill: rgb(var(--accent) / 0.08) !important; stroke: rgb(var(--accent)) !important; stroke-width: 1.5px; }
      .emph .nodeLabel { font-weight: 600; }
      sub, sup { font-size: 0.72em; line-height: 0; }
    `,
    flowchart: { htmlLabels: true, curve: "basis" as const, padding: 12, nodeSpacing: 36, rankSpacing: 44, diagramPadding: 4, useMaxWidth: true },
    sequence: { useMaxWidth: true, diagramMarginX: 8, diagramMarginY: 8 },
    pie: { useMaxWidth: true },
  };
}

// Label text the model writes as plain ASCII math ("F_c = T - mg", "v^2") gets real sub/superscripts and minus signs.
const MATHY = /([A-Za-z0-9)\]])(?:_\{([^}]+)\}|_([A-Za-z0-9]+)|\^\{([^}]+)\}|\^(-?[0-9]+|[a-z]))/g;
function prettifyLabels(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const el = n.parentElement;
    if (el && el.closest("foreignObject") && !el.closest(".katex")) nodes.push(n as Text);
  }
  for (const n of nodes) {
    let s = n.data;
    if (s.includes("=")) s = s.replace(/ - /g, " − ").replace(/ \* /g, " · ");
    if (!MATHY.test(s)) {
      if (s !== n.data) n.data = s;
      continue;
    }
    MATHY.lastIndex = 0;
    const frag = document.createDocumentFragment();
    let at = 0;
    for (const m of s.matchAll(MATHY)) {
      const i = m.index ?? 0;
      frag.append(s.slice(at, i) + m[1]);
      const sup = m[4] ?? m[5];
      const el = document.createElement(sup !== undefined ? "sup" : "sub");
      el.textContent = (sup ?? m[2] ?? m[3]).replace(/^-/, "−");
      frag.append(el);
      at = i + m[0].length;
    }
    frag.append(s.slice(at));
    n.replaceWith(frag);
  }
}

/** A ```mermaid block drawn as part of the reply. The source is one quiet click away. Mermaid (~1 MB) loads on the first diagram only. */
export function Diagram({ code }: { code: string }) {
  const dark = useResolvedTheme() === "dark";
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<"drawing" | "ok" | "failed">("drawing");
  const [showSource, setShowSource] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let live = true;
    const t = setTimeout(async () => {
      const { default: mermaid } = await import("mermaid");
      mermaid.initialize(mermaidConfig(dark));
      try {
        if (!(await mermaid.parse(code, { suppressErrors: true }))) throw new Error("invalid");
        const out = await mermaid.render(`zw-diagram-${++seq}`, code);
        if (!live || !host.current) return;
        // securityLevel "strict" runs mermaid's DOMPurify pass, so the SVG is safe to inject.
        host.current.innerHTML = out.svg;
        prettifyLabels(host.current);
        // In a narrow window, scroll a wide diagram sideways rather than shrink its labels past reading size.
        const svg = host.current.querySelector("svg");
        const w = svg?.viewBox.baseVal?.width;
        if (svg && w) svg.style.minWidth = `${Math.round(w * 0.85)}px`;
        setState("ok");
      } catch {
        if (live) setState("failed");
      }
    }, 120);
    return () => { live = false; clearTimeout(t); };
  }, [code, dark]);

  // A diagram wider than the reply scrolls sideways, so it must be reachable by keyboard too.
  useEffect(() => {
    const el = host.current;
    if (!el || state !== "ok") return;
    const check = () => { el.tabIndex = el.scrollWidth > el.clientWidth + 1 ? 0 : -1; };
    check();
    const ro = new ResizeObserver(check);
    ro.observe(el);
    return () => ro.disconnect();
  }, [state, showSource]);

  const copy = useCallback(() => {
    navigator.clipboard.writeText(code).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  }, [code]);

  if (state === "failed") return <VisualError what="diagram" code={code} />;
  return (
    <figure data-kind="diagram" className="group/diagram relative my-3 rounded-xl border border-line">
      {state === "drawing" && (
        <p className="flex h-24 items-center justify-center gap-2 text-[12.5px] text-ink-muted">
          <Loader2 aria-hidden className="h-3.5 w-3.5 animate-spin motion-reduce:animate-none" />
          Drawing the diagram…
        </p>
      )}
      <div
        ref={host}
        role="img"
        aria-label="Diagram"
        hidden={showSource || state !== "ok"}
        className="ring-focus overflow-x-auto rounded-xl px-3 py-3 [&_svg]:mx-auto [&_svg]:block [&_svg]:h-auto"
      />
      {showSource && (
        <pre className="max-h-80 overflow-auto px-4 py-3 pr-20 font-mono text-[12.5px] leading-relaxed text-ink-soft">{code}</pre>
      )}
      {state === "ok" && (
        <div className="absolute right-1.5 top-1.5 flex gap-0.5 rounded-lg bg-paper opacity-0 transition-opacity duration-150 ease-out focus-within:opacity-100 group-hover/diagram:opacity-100">
          <IconButton
            size="sm"
            icon={showSource ? <Workflow /> : <Code2 />}
            label={showSource ? "Show diagram" : "Show source"}
            onClick={() => setShowSource((v) => !v)}
          />
          <IconButton size="sm" icon={copied ? <Check /> : <Copy />} label="Copy source" onClick={copy} />
        </div>
      )}
    </figure>
  );
}
