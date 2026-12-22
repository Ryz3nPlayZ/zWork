import { Link, usePath } from "../lib/router";
import { GUIDES, formatDate, guideAt, type Guide } from "../lib/guides";
import { FinalCta } from "../sections/Closing";
import { Section } from "../sections/ui";
import { PageHeader } from "./PageHeader";

const KIND: Record<Guide["kind"], string> = { guide: "How-to guides", comparison: "Comparisons" };

function GuideList({ kind }: { kind: Guide["kind"] }) {
  const list = GUIDES.filter((g) => g.kind === kind);
  if (!list.length) return null;
  return (
    <div className="grid gap-6 border-t border-line py-12 lg:grid-cols-[240px_minmax(0,1fr)] lg:gap-12">
      <h2 className="text-[15px] font-semibold text-ink">{KIND[kind]}</h2>
      <ul className="flex flex-col">
        {list.map((g) => (
          <li key={g.slug} className="border-b border-line-soft last:border-b-0">
            <Link href={`/guides/${g.slug}`} className="group block py-6">
              <span className="block font-serif text-[26px] leading-tight text-ink decoration-line-strong underline-offset-4 group-hover:underline sm:text-[30px]">
                {g.title}
              </span>
              <span className="mt-2 block max-w-[64ch] text-[15px] leading-relaxed text-ink-muted">{g.description}</span>
            </Link>
          </li>
        ))}
      </ul>
    </div>
  );
}

export function GuidesPage() {
  return (
    <>
      <PageHeader eyebrow="Guides" title={<>Weekly paperwork, step by step.</>}>
        How to do the reports, spreadsheets and emails that come back every week, by hand or with zWork, and how zWork
        compares with other AI assistants.
      </PageHeader>
      <Section className="pb-12">
        <GuideList kind="guide" />
        <GuideList kind="comparison" />
      </Section>
      <FinalCta />
    </>
  );
}

export function GuidePage() {
  const g = guideAt(usePath());
  if (!g) return null;
  const related = GUIDES.filter((x) => x.slug !== g.slug)
    .sort((a, b) => Number(b.kind === g.kind) - Number(a.kind === g.kind))
    .slice(0, 3);
  return (
    <>
      <Section className="pb-16 pt-36 sm:pt-44">
        <article className="mx-auto max-w-[720px]">
          <nav aria-label="Breadcrumb" className="text-[14px] text-ink-muted">
            <Link href="/guides" className="underline decoration-line-strong underline-offset-4 hover:text-ink hover:decoration-ink">
              Guides
            </Link>
            <span className="mx-2 text-ink-faint" aria-hidden="true">
              /
            </span>
            {g.kind === "guide" ? "How-to" : "Comparison"}
          </nav>
          <h1 className="display mt-6 text-[42px] leading-[1.04] text-ink sm:text-[60px]">{g.title}</h1>
          <p className="mt-5 text-[14px] text-ink-muted">
            Updated <time dateTime={g.updated}>{formatDate(g.updated)}</time>
          </p>
          <div className="mt-10 border-l-2 border-ink pl-6">
            <p className="text-[13px] font-medium text-ink-muted">Short answer</p>
            <p className="mt-2 font-serif text-[23px] leading-[1.38] text-ink sm:text-[26px]">{g.answer}</p>
          </div>
          <div className="guide-prose mt-12" dangerouslySetInnerHTML={{ __html: g.html }} />
        </article>
      </Section>
      <Section className="pb-8">
        <div className="mx-auto max-w-[720px] border-t border-line pt-10">
          <h2 className="text-[15px] font-semibold text-ink">Related</h2>
          <ul className="mt-4 flex flex-col gap-3">
            {related.map((r) => (
              <li key={r.slug}>
                <Link
                  href={`/guides/${r.slug}`}
                  className="font-serif text-[22px] leading-snug text-ink underline decoration-line-strong underline-offset-4 hover:decoration-ink"
                >
                  {r.title}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      </Section>
      <FinalCta />
    </>
  );
}
