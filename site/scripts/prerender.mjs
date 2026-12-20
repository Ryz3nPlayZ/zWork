// Writes a real HTML file for every page after `vite build`, so search engines
// and AI crawlers that don't run JavaScript (GPTBot, ClaudeBot, PerplexityBot)
// read the page's text, title, canonical URL and structured data. The browser
// still renders with createRoot, which replaces this markup with the same page.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { render, PAGES, ORIGIN, FAQ, TIERS, GUIDES } from "../dist-ssr/entry-server.js";

const dist = new URL("../dist/", import.meta.url);
const template = readFileSync(new URL("index.html", dist), "utf8");
const esc = (s) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
const ld = (data) => `<script type="application/ld+json">${JSON.stringify(data).replace(/</g, "\\u003c")}</script>`;

const org = {
  "@context": "https://schema.org",
  "@type": "Organization",
  name: "zWork",
  url: ORIGIN,
  logo: `${ORIGIN}/zwork-icon.png`,
  sameAs: ["https://github.com/Ryz3nPlayZ/zWork"],
};
const app = {
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  name: "zWork",
  url: ORIGIN,
  description: PAGES["/"].description,
  applicationCategory: "BusinessApplication",
  operatingSystem: "macOS, Windows, Linux",
  downloadUrl: `${ORIGIN}/download`,
  license: "https://opensource.org/licenses/MIT",
  offers: TIERS.map((t) => ({ "@type": "Offer", name: t.name, price: String(t.monthly), priceCurrency: "USD" })),
};
const faq = {
  "@context": "https://schema.org",
  "@type": "FAQPage",
  mainEntity: FAQ.map(([q, a]) => ({ "@type": "Question", name: q, acceptedAnswer: { "@type": "Answer", text: a } })),
};
const EXTRA = { "/": [app], "/pricing": [app, faq], "/download": [app] };

/** The template with this page's head and body. `path: null` means not indexed. */
function page({ path, title, description, body = "", jsonld = [], type = "website" }) {
  const url = path && ORIGIN + (path === "/" ? "/" : path);
  const tags = [
    `<title>${esc(title)}</title>`,
    `<meta name="description" content="${esc(description)}" />`,
    url ? `<link rel="canonical" href="${url}" />` : `<meta name="robots" content="noindex" />`,
    `<meta property="og:type" content="${type}" />`,
    `<meta property="og:site_name" content="zWork" />`,
    `<meta property="og:title" content="${esc(title)}" />`,
    `<meta property="og:description" content="${esc(description)}" />`,
    url && `<meta property="og:url" content="${url}" />`,
    `<meta property="og:image" content="${ORIGIN}/og.png" />`,
    `<meta name="twitter:card" content="summary_large_image" />`,
    `<meta name="twitter:title" content="${esc(title)}" />`,
    `<meta name="twitter:description" content="${esc(description)}" />`,
    `<meta name="twitter:image" content="${ORIGIN}/og.png" />`,
    ...[org, ...jsonld].map(ld),
  ].filter(Boolean);
  const html = template
    .replace(/\s*<title>[^<]*<\/title>/, "")
    .replace(/\s*<meta (name="(description|twitter:[^"]+)"|property="og:[^"]+")[^>]*>/g, "")
    .replace("</head>", () => `  ${tags.join("\n    ")}\n  </head>`)
    .replace('<div id="root"></div>', () => `<div id="root">${body}</div>`);
  if (!html.includes(`<div id="root">${body}`)) throw new Error("index.html has no empty #root to fill");
  return html;
}

mkdirSync(new URL("guides/", dist), { recursive: true });
const file = (path) => (path === "/" ? "index.html" : `${path.slice(1)}.html`);
for (const [path, meta] of Object.entries(PAGES)) {
  const body = render(path);
  if (!/<h1[\s>]/.test(body)) throw new Error(`${path} rendered without an <h1>`);
  writeFileSync(new URL(file(path), dist), page({ path, ...meta, body, jsonld: EXTRA[path] ?? [] }));
}
for (const g of GUIDES) {
  const path = `/guides/${g.slug}`;
  const article = {
    "@context": "https://schema.org",
    "@type": "Article",
    headline: g.title,
    description: g.description,
    datePublished: g.published ?? g.updated,
    dateModified: g.updated,
    mainEntityOfPage: ORIGIN + path,
    image: `${ORIGIN}/og.png`,
    author: { "@type": "Organization", name: "zWork", url: ORIGIN },
    publisher: { "@type": "Organization", name: "zWork", logo: { "@type": "ImageObject", url: `${ORIGIN}/zwork-icon.png` } },
  };
  const crumbs = {
    "@context": "https://schema.org",
    "@type": "BreadcrumbList",
    itemListElement: [
      { "@type": "ListItem", position: 1, name: "Guides", item: `${ORIGIN}/guides` },
      { "@type": "ListItem", position: 2, name: g.title, item: ORIGIN + path },
    ],
  };
  const faqLd = g.faq.length && {
    "@context": "https://schema.org",
    "@type": "FAQPage",
    mainEntity: g.faq.map(([q, a]) => ({ "@type": "Question", name: q, acceptedAnswer: { "@type": "Answer", text: a } })),
  };
  const body = render(path);
  if (!body.includes("guide-prose")) throw new Error(`${path} rendered without its article`);
  writeFileSync(new URL(`guides/${g.slug}.html`, dist), page({ path, title: g.title, description: g.description, body, jsonld: [article, crumbs, faqLd].filter(Boolean), type: "article" }));
}

// Vercel serves 404.html with a 404 status; invite links (/join/<code>) get the plain app shell (vercel.json).
writeFileSync(new URL("404.html", dist), page({ path: null, title: "Not found · zWork", description: PAGES["/"].description, body: render("/404") }));
writeFileSync(new URL("join.html", dist), page({ path: null, title: "Join a group chat · zWork", description: "Open a zWork group chat invite." }));

const paths = Object.keys(PAGES);
const loc = (p) => ORIGIN + (p === "/" ? "/" : p);
const urls = [
  ...paths.map((p) => `  <url><loc>${loc(p)}</loc></url>`),
  ...GUIDES.map((g) => `  <url><loc>${loc(`/guides/${g.slug}`)}</loc><lastmod>${g.updated}</lastmod></url>`),
];
writeFileSync(
  new URL("sitemap.xml", dist),
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.join("\n")}\n</urlset>\n`,
);
writeFileSync(
  new URL("llms.txt", dist),
  `# zWork\n\n> ${PAGES["/"].description}\n\n## Pages\n\n${paths
    .map((p) => `- [${PAGES[p].title}](${ORIGIN}${p === "/" ? "/" : p}): ${PAGES[p].description}`)
    .join("\n")}\n${GUIDES.map((g) => `- [${g.title}](${loc(`/guides/${g.slug}`)}): ${g.description}`).join("\n")}\n- [Source code on GitHub](https://github.com/Ryz3nPlayZ/zWork): MIT licensed desktop app, agent and local backend.\n\n## Questions\n\n${FAQ.map(([q, a]) => `### ${q}\n\n${a}`).join("\n\n")}\n`,
);
console.log(`prerendered ${paths.length} pages, ${GUIDES.length} guides, 404.html, join.html, sitemap.xml, llms.txt`);
process.exit(0); // GSAP leaves timers running in Node.
