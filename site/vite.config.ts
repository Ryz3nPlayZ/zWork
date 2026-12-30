import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { marked } from "marked";

const REQUIRED = ["title", "description", "kind", "updated", "answer"];

/** content/guides/*.md becomes { ...front matter, html } at build time, so no Markdown parser ships to visitors. */
function guides(): Plugin {
  return {
    name: "zwork-guides",
    async transform(src, id) {
      if (!/\/content\/guides\/[^/]+\.md$/.test(id)) return;
      const fm = src.replace(/\r\n/g, "\n").match(/^---\n([\s\S]*?)\n---\n/);
      if (!fm) this.error(`${id}: no front matter`);
      const meta: Record<string, string> = {};
      for (const line of fm[1].split("\n")) {
        const i = line.indexOf(":");
        if (i > 0) meta[line.slice(0, i).trim()] = line.slice(i + 1).trim();
      }
      const missing = REQUIRED.filter((k) => !meta[k]);
      if (missing.length) this.error(`${id}: front matter is missing ${missing.join(", ")}`);
      const body = src.replace(/\r\n/g, "\n").slice(fm[0].length);
      const html = await marked.parse(body);
      // "### question" blocks under "## FAQ" become FAQPage structured data in the prerender.
      const plain = (md: string) => md.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[*`]/g, "").replace(/\s+/g, " ").trim();
      const faq = (body.split(/^## FAQ\s*$/m)[1] ?? "")
        .split(/^### /m)
        .slice(1)
        .map((b) => [plain(b.slice(0, b.indexOf("\n"))), plain(b.slice(b.indexOf("\n")))]);
      return { code: `export default ${JSON.stringify({ ...meta, html, faq })};`, map: null };
    },
  };
}

/** legal/PRIVACY.md and TERMS.md become { title, html }: the "# heading" is the page title. */
function policy(): Plugin {
  return {
    name: "zwork-policy",
    async transform(src, id) {
      if (!/\/legal\/(PRIVACY|TERMS)\.md$/.test(id)) return;
      const m = src.replace(/\r\n/g, "\n").match(/^# (.+)\n([\s\S]*)$/);
      if (!m) return this.error(`${id}: no "# title" on the first line`);
      return { code: `export default ${JSON.stringify({ title: m[1], html: await marked.parse(m[2]) })};`, map: null };
    },
  };
}

export default defineConfig({
  plugins: [guides(), policy(), react(), tailwindcss()],
  // The changelog page reads ../CHANGELOG.md at build time.
  server: { fs: { allow: [".."] } },
});
