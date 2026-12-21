export type Guide = {
  slug: string;
  title: string;
  description: string;
  /** "guide" for how-tos, "comparison" for zWork against another product. */
  kind: "guide" | "comparison";
  /** YYYY-MM-DD, shown on the page and used as the sitemap's lastmod. */
  updated: string;
  /** The one-paragraph answer that opens the page. */
  answer: string;
  html: string;
  /** Question and answer pairs from the page's FAQ section. */
  faq: [string, string][];
};

const files = import.meta.glob<{ default: Omit<Guide, "slug"> }>("../../content/guides/*.md", { eager: true });

export const GUIDES: Guide[] = Object.entries(files)
  .map(([path, mod]) => ({ ...mod.default, slug: path.split("/").pop()!.replace(/\.md$/, "") }))
  .sort((a, b) => b.updated.localeCompare(a.updated) || a.title.localeCompare(b.title));

export const guideAt = (path: string) => (path.startsWith("/guides/") ? GUIDES.find((g) => `/guides/${g.slug}` === path) : undefined);

export const formatDate = (iso: string) =>
  new Date(`${iso}T12:00:00Z`).toLocaleDateString("en-US", { year: "numeric", month: "long", day: "numeric", timeZone: "UTC" });
