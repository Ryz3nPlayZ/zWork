import { ChangelogPage } from "./pages/Changelog";
import { useLayoutEffect, useState, type ComponentType } from "react";
import gsap from "gsap";
import { ScrollSmoother } from "gsap/ScrollSmoother";
import { ScrollTrigger } from "gsap/ScrollTrigger";
import { Footer } from "./sections/Closing";
import { Nav } from "./sections/Hero";
import { Preloader } from "./sections/Preloader";
import { usePath, useHash, useNavSeq } from "./lib/router";
import { Home } from "./pages/Home";
import { Features } from "./pages/Features";
import { PricingPage } from "./pages/Pricing";
import { OpenSourcePage } from "./pages/OpenSource";
import { DownloadPage } from "./pages/Download";
import { PrivacyPage, TermsPage } from "./pages/Policy";
import { NotFound } from "./pages/NotFound";
import { JoinPage } from "./pages/Join";
import { PAGES } from "./lib/seo";
import { guideAt } from "./lib/guides";
import { GuidePage, GuidesPage } from "./pages/Guides";

gsap.registerPlugin(ScrollSmoother, ScrollTrigger);

const page = (page: ComponentType, path: string) => ({ page, title: PAGES[path].title });
const ROUTES: Record<string, { page: ComponentType; title: string }> = {
  "/": page(Home, "/"),
  "/features": page(Features, "/features"),
  "/pricing": page(PricingPage, "/pricing"),
  "/open-source": page(OpenSourcePage, "/open-source"),
  "/download": page(DownloadPage, "/download"),
  "/changelog": page(ChangelogPage, "/changelog"),
  "/guides": page(GuidesPage, "/guides"),
  "/privacy": page(PrivacyPage, "/privacy"),
  "/terms": page(TermsPage, "/terms"),
};
const NOT_FOUND = { page: NotFound, title: "Not found · zWork" };
const JOIN = { page: JoinPage, title: "Join a group chat · zWork" };

const NAV_OFFSET = 80;

export default function App() {
  const path = usePath();
  const hash = useHash();
  const seq = useNavSeq();
  const guide = guideAt(path);
  const route =
    ROUTES[path] ?? (guide ? { page: GuidePage, title: guide.title } : path.startsWith("/join/") ? JOIN : NOT_FOUND);
  const Page = route.page;
  // Every ScrollTrigger must be created after the smoother, so the page only
  // renders once it exists. Child layout effects run before this one.
  // The build-time prerender renders the page straight away; the browser waits for the smoother.
  const [ready, setReady] = useState(() => typeof window === "undefined");

  useLayoutEffect(() => {
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const smoother = reduce
      ? null
      : ScrollSmoother.create({ wrapper: "#smooth-wrapper", content: "#smooth-content", smooth: 1.1, smoothTouch: false });
    setReady(true);
    return () => smoother?.kill();
  }, []);

  // New page: start at the top (or at the #section asked for) and let every
  // trigger re-measure against the new layout.
  useLayoutEffect(() => {
    if (!ready) return;
    document.title = route.title;
    const smoother = ScrollSmoother.get();
    const target = hash ? document.getElementById(decodeURIComponent(hash.slice(1))) : null;
    if (!target) {
      smoother ? smoother.scrollTop(0) : window.scrollTo(0, 0);
    }
    const id = requestAnimationFrame(() => {
      ScrollTrigger.refresh();
      if (!target) return;
      if (smoother) smoother.scrollTo(target, true, `top ${NAV_OFFSET}px`);
      else window.scrollTo({ top: target.getBoundingClientRect().top + window.scrollY - NAV_OFFSET, behavior: "smooth" });
    });
    return () => cancelAnimationFrame(id);
  }, [ready, path, hash, seq, route.title]);

  return (
    <>
      <a
        href="#main"
        className="sr-only z-[90] rounded-full bg-ink px-4 py-2 text-paper focus:not-sr-only focus:fixed focus:left-4 focus:top-4"
      >
        Skip to content
      </a>
      <Preloader />
      {ready && <Nav />}
      <div id="smooth-wrapper">
        <div id="smooth-content">
          {ready && (
            <>
              <main id="main">
                <Page key={path} />
              </main>
              <Footer />
            </>
          )}
        </div>
      </div>
    </>
  );
}
