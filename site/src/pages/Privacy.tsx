import policy from "../../../legal/PRIVACY.md";
import { Section } from "../sections/ui";

/** legal/PRIVACY.md is the only copy of the policy; vite.config.ts turns it into HTML. */
export function PrivacyPage() {
  return (
    <Section className="pb-24 pt-36 sm:pt-44">
      <article className="mx-auto max-w-[720px]">
        <h1 className="display text-[42px] leading-[1.04] text-ink sm:text-[60px]">{policy.title}</h1>
        <div className="guide-prose mt-10" dangerouslySetInnerHTML={{ __html: policy.html }} />
      </article>
    </Section>
  );
}
