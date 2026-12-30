import privacy from "../../../legal/PRIVACY.md";
import terms from "../../../legal/TERMS.md";
import { Section } from "../sections/ui";

/** The files in legal/ are the only copy of these texts; vite.config.ts turns them into HTML. */
function Policy({ title, html }: { title: string; html: string }) {
  return (
    <Section className="pb-24 pt-36 sm:pt-44">
      <article className="mx-auto max-w-[720px]">
        <h1 className="display text-[42px] leading-[1.04] text-ink sm:text-[60px]">{title}</h1>
        <div className="guide-prose mt-10" dangerouslySetInnerHTML={{ __html: html }} />
      </article>
    </Section>
  );
}

export const PrivacyPage = () => <Policy {...privacy} />;
export const TermsPage = () => <Policy {...terms} />;
