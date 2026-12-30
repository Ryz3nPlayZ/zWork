import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  BookOpen,
  ChevronLeft,
  ExternalLink,
  Loader2,
  Plus,
  RefreshCw,
  Search,
} from "lucide-react";
import { useApp } from "../lib/store";
import { cn } from "../lib/cn";
import { api, type PackResult, type SkillMeta, type StorePack, type StoreSkill, type StoreSkillDetail } from "../lib/api";
import { IconButton } from "./IconButton";
import { SkillDoc } from "./SkillDoc";
import {
  Badge,
  Button,
  Card,
  CardGrid,
  EmptyState,
  ListGroup,
  ListRow,
  PageShell,
  SectionHeading,
  useConfirm,
} from "./page/Page";

/**
 * Skills that come with zWork and matter for everyday paperwork, in plain
 * words. The rest of the bundled skills (building software, brand kits,
 * testing tools) are counted, not listed.
 */
const INCLUDED: Record<string, { title: string; blurb: string }> = {
  pdf: { title: "PDF files", blurb: "Read, fill in, merge and split PDFs." },
  docx: { title: "Word documents", blurb: "Write and edit Word documents, tracked changes included." },
  xlsx: { title: "Spreadsheets", blurb: "Build and fix Excel sheets with formulas and charts." },
  pptx: { title: "Slide decks", blurb: "Make and edit PowerPoint presentations." },
  "doc-coauthoring": { title: "Writing documents together", blurb: "Plan and draft longer documents with you, section by section." },
  "internal-comms": { title: "Team updates", blurb: "Status reports, newsletters and announcements for your team." },
  "academic-research": { title: "Academic research", blurb: "Find papers and help with literature reviews and citations." },
  "theme-factory": { title: "Document themes", blurb: "Give slides, documents and reports one consistent look." },
  "canvas-design": { title: "Posters and visuals", blurb: "Design posters and simple visuals as images or PDFs." },
  "computer-use": { title: "Apps on your Mac", blurb: "Work in apps like Notes, Mail and Finder for you." },
  "zbctl-browser": { title: "Your web browser", blurb: "Work in your own Chrome, on sites you're signed in to." },
};

const OTHER_APPS: Record<string, string> = {
  claude: "Claude",
  codex: "Codex",
  agents: "other AI apps",
  pi: "Pi",
  opencode: "OpenCode",
};

/** "meeting-notes" → "Meeting notes". */
function humanize(name: string): string {
  const words = name.replace(/^[a-z0-9]+:/, "").split(/[-_]+/).filter(Boolean);
  const text = words.join(" ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Pack skills whose name doesn't read well when humanized. */
const PACK_TITLES: Record<string, string> = { "ap-processor": "Accounts payable" };
/** Where the backend says the pack's own skills come from. */
const OWN_SOURCE = "Ryz3nPlayZ/zWork";
const packTitle = (name: string) => PACK_TITLES[name] ?? humanize(name);

function SkillTile({ name, size = "md" }: { name: string; size?: "sm" | "md" | "lg" }) {
  return <SkillDoc name={name} size={size} />;
}

function friendlyStoreError(raw: string, name?: string): string {
  const code = raw.match(/"error":"([a-z_0-9]+)"/)?.[1] ?? "";
  if (code === "skill_name_taken") return `You already have a skill called ${name ?? "this"}, so this one wasn't added.`;
  if (code === "skills_unreachable" || /Failed to fetch|NetworkError/i.test(raw)) return "Couldn't reach skills.sh. Check your internet connection and try again.";
  if (code === "skill_not_found") return "This skill isn't on skills.sh any more.";
  if (code === "skill_too_large") return "This skill is too big to add.";
  if (code.startsWith("skill_md") || code === "skill_files_invalid" || code === "skill_name_invalid") return "This skill isn't set up in a way zWork can use.";
  if (code === "skill_write_failed") return "Couldn't save the skill on this computer. Try again.";
  if (code === "skill_pack_running") return "The pack is already being added. Give it a moment.";
  if (code === "skill_not_removable") return "zWork didn't add this skill, so it can't remove it.";
  return "Something went wrong. Try again.";
}

/** Plain words for what the install scan spotted in a skill's programs. */
const SCAN_FLAG_TEXT: Record<string, string> = {
  online: "can go online",
  secrets: "can read saved passwords and keys",
  ai_settings: "can change the settings of zWork or other AI apps",
  startup: "can set themselves to start on their own",
};

function plural(n: number, one: string, many = `${one}s`) {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

type Category = { key: string; title: string };
type Browse = { skills: StoreSkill[]; more: StoreSkill[]; offline: boolean };

// Kept while the app runs, so coming back to Skills doesn't wait on skills.sh again.
let categoriesCache: Category[] | null = null;
let packCache: StorePack | null = null;
const browseCache = new Map<string, Browse>();
let lastCategory = "popular";
const SMALL_BUSINESS = "small-business";

/** An added skill as the store knows it, so its page can open. */
function storeSkillOf(s: SkillMeta): StoreSkill {
  const id = s.store_id ?? "";
  for (const b of browseCache.values()) {
    const hit = [...b.skills, ...b.more].find((x) => x.id === id);
    if (hit) return hit;
  }
  return { id, name: s.name, source: id.split("/").slice(0, 2).join("/") };
}

export function SkillsPage() {
  const openLanding = useApp((s) => s.openLanding);
  const [installed, setInstalled] = useState<SkillMeta[] | null>(null);
  const [categories, setCategories] = useState<Category[] | null>(categoriesCache);
  const [category, setCategory] = useState(lastCategory);
  const [browse, setBrowse] = useState<Browse | null>(browseCache.get(lastCategory) ?? null);
  const [pack, setPack] = useState<StorePack | null>(packCache);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<StoreSkill[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [openId, setOpenId] = useState<StoreSkill | null>(null);
  const [showOthers, setShowOthers] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmDialog, confirm] = useConfirm();
  const topRef = useRef<HTMLDivElement>(null);

  async function loadInstalled() {
    try {
      setInstalled((await api.skills()).skills);
    } catch {
      setInstalled([]);
    }
  }

  async function loadShelf() {
    try {
      const { categories, pack } = await api.skillStoreShelf();
      categoriesCache = categories;
      packCache = pack ?? null;
      setCategories(categories);
      setPack(packCache);
    } catch {
      setCategories([]);
    }
  }

  async function loadCategory(key: string) {
    try {
      const b = await api.skillStoreBrowse(key);
      // Offline answers aren't kept, so the next visit tries skills.sh again.
      if (!b.offline) browseCache.set(key, b);
      if (lastCategory === key) setBrowse(b);
    } catch {
      if (lastCategory === key) setBrowse({ skills: [], more: [], offline: true });
    }
  }

  function pickCategory(key: string) {
    lastCategory = key;
    setCategory(key);
    setBrowse(browseCache.get(key) ?? null);
    if (!browseCache.has(key)) void loadCategory(key);
  }

  useEffect(() => {
    void loadInstalled();
    if (!categoriesCache) void loadShelf();
    if (!browseCache.has(lastCategory)) void loadCategory(lastCategory);
  }, []);

  // Search skills.sh as you type, after a short pause.
  const q = query.trim();
  useEffect(() => {
    if (q.length < 2) {
      setResults(null);
      setSearchError(null);
      return;
    }
    let live = true;
    setSearching(true);
    const t = window.setTimeout(() => {
      api
        .skillStoreSearch(q)
        .then(({ skills }) => {
          if (!live) return;
          setResults(skills);
          setSearchError(null);
        })
        .catch((e) => live && setSearchError(friendlyStoreError(String(e?.message ?? e))))
        .finally(() => live && setSearching(false));
    }, 350);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [q]);

  useEffect(() => {
    topRef.current?.closest(".overflow-y-auto")?.scrollTo({ top: 0 });
  }, [openId]);

  const byName = useMemo(() => new Map((installed ?? []).map((s) => [s.name, s])), [installed]);
  const packIds = new Set((pack?.skills ?? []).map((s) => s.id));
  const fromPack = (s: SkillMeta) => s.source === "user" && !!s.store_id && packIds.has(s.store_id);
  // The pack's skills show in the pack, not one by one.
  const added = (installed ?? []).filter((s) => s.source === "user" && !fromPack(s));
  const packAdded = (installed ?? []).filter(fromPack);
  const includedOrder = Object.keys(INCLUDED);
  const included = (installed ?? [])
    .filter((s) => s.source === "bundled" && INCLUDED[s.name])
    .sort((a, b) => includedOrder.indexOf(a.name) - includedOrder.indexOf(b.name));
  const behindTheScenes = (installed ?? []).filter((s) => s.source === "bundled" && !INCLUDED[s.name]).length;
  const fromOthers = (installed ?? []).filter((s) => s.source !== "user" && s.source !== "bundled");

  async function remove(skill: SkillMeta) {
    const ok = await confirm({
      title: `Remove ${humanize(skill.name)}?`,
      body: skill.store_id
        ? "zWork will stop using this skill. You can add it again from the store any time."
        : "zWork will stop using this skill and forget its steps. You can save it again from a chat.",
      confirmLabel: "Remove",
    });
    if (!ok) return false;
    try {
      await api.skillStoreRemove(skill.name);
      await loadInstalled();
      return true;
    } catch (e: any) {
      setError(friendlyStoreError(String(e?.message ?? e)));
      return false;
    }
  }

  async function refresh() {
    setRefreshing(true);
    try {
      browseCache.clear();
      await Promise.all([loadInstalled(), loadShelf(), loadCategory(lastCategory)]);
    } finally {
      setRefreshing(false);
    }
  }

  const ask = (prompt: string) => {
    openLanding();
    useApp.setState({ draftInject: { chatId: "", text: prompt, nonce: Date.now() } });
  };

  if (openId) {
    return (
      <>
        <SkillDetail
          skill={openId}
          backLabel={q.length >= 2 ? "Search results" : "Skills"}
          onBack={() => setOpenId(null)}
          onChanged={loadInstalled}
          onRemove={async (name) => {
            const s = byName.get(name);
            return s ? remove(s) : false;
          }}
          onAsk={ask}
        />
        {confirmDialog}
      </>
    );
  }

  const storeCard = (s: StoreSkill) => {
    const have = byName.get(s.name);
    return (
      <Card
        key={s.id}
        icon={<SkillTile name={s.name} />}
        title={s.title ?? humanize(s.name)}
        description={s.description ?? `From ${s.source}`}
        footer={s.installs ? <span className="text-ink">{plural(s.installs, "install")}</span> : undefined}
        corner={have ? <Badge tone="success">{have.source === "user" ? "Added" : "Already here"}</Badge> : undefined}
        onClick={() => setOpenId(s)}
      />
    );
  };

  const packSection = pack ? (
    <PackSection
      pack={pack}
      added={packAdded}
      onOpen={(s) => setOpenId({ id: s.id, name: s.name, title: packTitle(s.name), source: s.id.split("/").slice(0, 2).join("/") })}
      onChanged={loadInstalled}
      askFirst={confirm}
    />
  ) : null;
  const categoryTitle = categories?.find((c) => c.key === category)?.title ?? "Popular";

  // The sidecar already keeps the results named for what you typed.
  const shown = results ?? [];

  let body: React.ReactNode;
  if (q.length >= 2) {
    const mine = (installed ?? []).filter((s) => `${s.name} ${INCLUDED[s.name]?.title ?? ""} ${s.description}`.toLowerCase().includes(q.toLowerCase()));
    body = (
      <>
        {mine.length > 0 && (
          <section className="mb-8">
            <SectionHeading title="Already in zWork" count={mine.length} />
            <ListGroup>
              {mine.slice(0, 8).map((s) => (
                <ListRow
                  key={`${s.source}:${s.name}`}
                  icon={<SkillTile name={s.name} size="sm" />}
                  title={INCLUDED[s.name]?.title ?? humanize(s.name)}
                  meta={INCLUDED[s.name]?.blurb ?? s.description}
                  onClick={s.store_id ? () => setOpenId(storeSkillOf(s)) : undefined}
                />
              ))}
            </ListGroup>
          </section>
        )}
        {searchError ? (
          <EmptyState compact icon={<Search />} title="Couldn't search skills.sh" body={searchError} />
        ) : results === null || (searching && !results.length) ? (
          <div className="flex h-24 items-center justify-center text-ink-muted">
            <Loader2 className="h-4 w-4 animate-spin" />
          </div>
        ) : shown.length ? (
          <section className="mb-8">
            <SectionHeading title="On skills.sh" count={shown.length} description="Skills shared by other people. Open one to see exactly what it tells zWork to do before you add it." />
            <CardGrid>{shown.map(storeCard)}</CardGrid>
          </section>
        ) : (
          <EmptyState compact icon={<Search />} title={`No skills match “${q}”`} body="Try a word for the task, like invoices, minutes or lesson plan." />
        )}
      </>
    );
  } else {
    body = (
      <>
        {added.length > 0 && (
          <section className="mb-8">
            <SectionHeading title="Added by you" count={added.length} />
            <ListGroup>
              {added.map((s) => (
                <ListRow
                  key={s.name}
                  icon={<SkillTile name={s.name} size="sm" />}
                  title={humanize(s.name)}
                  meta={s.description}
                  onClick={s.store_id ? () => setOpenId(storeSkillOf(s)) : undefined}
                  trailing={
                    s.store_id || s.saved ? (
                      <Button onClick={() => void remove(s)}>Remove</Button>
                    ) : (
                      <span>In your skills folder</span>
                    )
                  }
                />
              ))}
            </ListGroup>
          </section>
        )}

        {/* The pack leads Small business, and stays in view once any of it is added. */}
        {pack && installed && (packAdded.length > 0 || category === SMALL_BUSINESS) && packSection}

        <section className="mb-8">
          <SectionHeading
            title={categoryTitle}
            description={
              category === "popular"
                ? "Picked from skills.sh for everyday tasks, most installed first."
                : "Picked from skills.sh, most installed first."
            }
          />
          {browse?.offline && (
            <p role="status" className="mb-3 flex items-start gap-2 rounded-xl border border-line bg-paper px-3.5 py-2.5 text-[12.5px] text-ink-muted">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-warning" />
              <span>
                Couldn't reach skills.sh, so install counts and more skills aren't showing. You can still open these
                picks; adding one needs the connection back.
              </span>
            </p>
          )}
          {browse === null ? (
            <div className="flex h-24 items-center justify-center text-ink-muted">
              <Loader2 className="h-4 w-4 animate-spin" />
            </div>
          ) : (
            <CardGrid>{browse.skills.map(storeCard)}</CardGrid>
          )}
        </section>

        {browse && browse.more.length > 0 && (
          <section className="mb-8">
            <SectionHeading
              title="More on skills.sh"
              description="Shared by other people and not checked by zWork. Open one to see what it tells zWork to do before you add it."
            />
            <CardGrid>{browse.more.map(storeCard)}</CardGrid>
          </section>
        )}

        {included.length > 0 && (
          <section className="mb-8">
            <SectionHeading
              title="Included with zWork"
              count={included.length}
              description={behindTheScenes > 0 ? `zWork also has ${plural(behindTheScenes, "more skill")} it uses behind the scenes.` : undefined}
            />
            <ListGroup>
              {included.map((s) => (
                <ListRow
                  key={s.name}
                  icon={<SkillTile name={s.name} size="sm" />}
                  title={INCLUDED[s.name].title}
                  meta={INCLUDED[s.name].blurb}
                />
              ))}
            </ListGroup>
          </section>
        )}

        {fromOthers.length > 0 && (
          <section className="mb-8">
            <SectionHeading
              title="From other apps on this computer"
              count={fromOthers.length}
              description="zWork can also use skills you set up for other AI apps. Manage them in those apps."
              action={<Button onClick={() => setShowOthers((v) => !v)}>{showOthers ? "Hide" : "Show"}</Button>}
            />
            {showOthers && (
              <ListGroup>
                {fromOthers.map((s) => (
                  <ListRow
                    key={`${s.source}:${s.name}`}
                    icon={<SkillTile name={s.name} size="sm" />}
                    title={humanize(s.name)}
                    meta={s.description}
                    trailing={<span>{s.source === "project" ? "This folder" : `From ${OTHER_APPS[s.source ?? ""] ?? s.source}`}</span>}
                  />
                ))}
              </ListGroup>
            )}
          </section>
        )}
      </>
    );
  }

  return (
    <PageShell
      title="Skills"
      subtitle="Skills teach zWork how to do a kind of task your way, like proofreading an essay, planning a trip or tidying a budget."
      actions={
        <IconButton
          icon={refreshing ? <Loader2 className="animate-spin" /> : <RefreshCw />}
          label="Refresh"
          variant="outline"
          onClick={() => void refresh()}
        />
      }
      toolbar={
        <div className="flex w-full flex-col gap-3">
          <label className="relative block w-full">
            <Search className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-ink-faint" />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search thousands of skills on skills.sh"
              aria-label="Search skills"
              className="h-11 w-full rounded-xl border border-line bg-paper-raised pl-10 pr-3.5 text-[14px] text-ink placeholder:text-ink-faint transition-colors duration-150 ease-smooth focus:border-line-strong focus:outline-none"
            />
          </label>
          {q.length < 2 && categories && categories.length > 0 && (
            <div role="group" aria-label="Kinds of skills" className="flex flex-wrap gap-1.5">
              {categories.map((c) => (
                <button
                  key={c.key}
                  type="button"
                  aria-pressed={c.key === category}
                  onClick={() => pickCategory(c.key)}
                  className={cn(
                    "press ring-focus h-8 rounded-full border px-3 text-[12.5px] font-medium transition-colors duration-150 ease-smooth",
                    c.key === category
                      ? "border-ink bg-ink text-paper"
                      : "border-line text-ink-muted hover:bg-state-hover hover:text-ink",
                  )}
                >
                  {c.title}
                </button>
              ))}
            </div>
          )}
        </div>
      }
    >
      <div ref={topRef} />
      {error && (
        <p role="alert" className="mb-4 rounded-xl border border-error/20 bg-error/10 px-3.5 py-2.5 text-[12.5px] text-error">{error}</p>
      )}
      {body}
      {confirmDialog}
    </PageShell>
  );
}

/**
 * A plugin's skills added in one go. They call on each other (closing the
 * month runs the cash-flow skill), so they're offered together.
 */
function PackSection({
  pack,
  added,
  onOpen,
  onChanged,
  askFirst,
}: {
  pack: StorePack;
  added: SkillMeta[];
  onOpen: (s: { id: string; name: string }) => void;
  onChanged: () => Promise<void>;
  askFirst: ReturnType<typeof useConfirm>[1];
}) {
  const [busy, setBusy] = useState<"adding" | "removing" | null>(null);
  const [note, setNote] = useState<string | null>(null);
  // The last install's outcome, from our own request or, when the page was
  // reopened, from the backend, which keeps it after the run ends.
  const [last, setLast] = useState<PackResult | { error: string } | null>(null);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const total = pack.skills.length;
  const have = new Set(added.map((s) => s.name));
  const missing = total - pack.skills.filter((s) => have.has(s.name)).length;

  // Set when this page found an install already running (it was left and
  // reopened mid-install): no request of ours will say when it ends.
  const watching = useRef(false);

  useEffect(() => {
    let live = true;
    void api.skillStorePackProgress().then((p) => {
      if (!live) return;
      if (p.running) {
        watching.current = true;
        setProgress(p);
        setBusy("adding");
      } else {
        setLast(p.last);
      }
    }, () => {});
    return () => {
      live = false;
    };
  }, []);

  // The install is one request; ask the backend how far it got while it runs.
  useEffect(() => {
    if (busy !== "adding") return setProgress(null);
    let live = true;
    const t = setInterval(() => {
      void api.skillStorePackProgress().then((p) => {
        if (!live) return;
        setProgress(p);
        if (!p.running && watching.current) {
          watching.current = false;
          setLast(p.last);
          void onChanged().finally(() => live && setBusy(null));
        }
      }, () => {});
    }, 500);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [busy]);
  const adding = progress && progress.done > 0 ? `Adding ${Math.min(progress.done, progress.total)} of ${progress.total}` : "Adding";

  // Only skills that are still missing: one added since, by hand or by a
  // retry, no longer needs a word.
  let lastNote: string | null = null;
  if (last && "error" in last) {
    if (missing > 0) lastNote = friendlyStoreError(`"error":"${last.error}"`);
  } else if (last) {
    const failed = last.failed.filter((f) => !have.has(f.name));
    if (failed.length) {
      const names = failed.map((f) => packTitle(f.name)).join(", ");
      lastNote = `${plural(failed.length, "skill")} ${failed.length === 1 ? "wasn't" : "weren't"} added (${names}). ${friendlyStoreError(`"error":"${failed[0].error}"`, packTitle(failed[0].name))}`;
    }
  }
  const shownNote = note ?? (busy ? null : lastNote);

  async function addAll() {
    setProgress(null);
    setBusy("adding");
    setNote(null);
    setLast(null);
    try {
      setLast(await api.skillStoreInstallPack());
    } catch (e: any) {
      setNote(friendlyStoreError(String(e?.message ?? e)));
    } finally {
      await onChanged();
      setBusy(null);
    }
  }

  async function removeAll() {
    const ok = await askFirst({
      title: `Remove the ${pack.title.toLowerCase()}?`,
      body: `zWork will stop using its ${plural(added.length, "skill")}. You can add them again any time.`,
      confirmLabel: "Remove",
    });
    if (!ok) return;
    setBusy("removing");
    setNote(null);
    setLast(null);
    try {
      for (const s of added) await api.skillStoreRemove(s.name);
    } catch (e: any) {
      setNote(friendlyStoreError(String(e?.message ?? e)));
    } finally {
      await onChanged();
      setBusy(null);
    }
  }

  const spinner = <Loader2 className="animate-spin" />;
  let action: React.ReactNode;
  if (added.length === 0) {
    action = (
      <Button variant="primary" disabled={!!busy} onClick={() => void addAll()} icon={busy ? spinner : <Plus />}>
        <span className="tabular-nums">{busy ? adding : `Add all ${total}`}</span>
      </Button>
    );
  } else {
    action = (
      <div className="flex flex-wrap items-center gap-2">
        {missing === 0 ? (
          <Badge tone="success">Added</Badge>
        ) : (
          <Button disabled={!!busy} onClick={() => void addAll()} icon={busy === "adding" ? spinner : <Plus />}>
            <span className="tabular-nums">{busy === "adding" ? adding : `Add the other ${missing}`}</span>
          </Button>
        )}
        <Button disabled={!!busy} onClick={() => void removeAll()} icon={busy === "removing" ? spinner : undefined}>
          {busy === "removing" ? "Removing" : "Remove all"}
        </Button>
      </div>
    );
  }

  return (
    <section className="mb-8" aria-labelledby="pack-title">
      <div className="relative overflow-hidden rounded-2xl border border-line bg-paper-raised p-5">
        {busy === "adding" && (
          <div
            className="absolute inset-x-0 top-0 h-1 bg-ink/[0.08]"
            role="progressbar"
            aria-label={`Adding the ${pack.title.toLowerCase()}`}
            aria-valuemin={0}
            aria-valuemax={progress?.total ?? total}
            aria-valuenow={Math.min(progress?.done ?? 0, progress?.total ?? total)}
          >
            <div
              className="h-full origin-left bg-accent transition-transform duration-300 ease-smooth motion-reduce:transition-none"
              style={{ transform: `scaleX(${progress ? Math.min(progress.done / progress.total, 1) : 0})` }}
            />
          </div>
        )}
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="min-w-0 max-w-[60ch]">
            <h2 id="pack-title" className="text-[15px] font-semibold text-ink">{pack.title}</h2>
            <p className="mt-1 text-[13px] leading-relaxed text-ink-soft">
              {total} skills for running a small business, most of them from Anthropic: chase unpaid invoices, pay bills, close the month, get payroll and taxes ready, sort your inbox, check contracts, write proposals, plan big jobs and hand work over. They work from what you give them, like a spreadsheet export, a PDF or a pasted email, and ask before anything is sent or paid.
            </p>
          </div>
          {action}
        </div>
        <ul className="mt-4 flex flex-wrap gap-1.5" aria-label={`Skills in the ${pack.title.toLowerCase()}`}>
          {pack.skills.map((s) => (
            <li key={s.id}>
              <button
                type="button"
                onClick={() => onOpen(s)}
                className="press ring-focus rounded-full border border-line px-2.5 py-1 text-[12px] text-ink-soft transition-colors duration-150 ease-snap hover:bg-state-hover hover:text-ink"
              >
                {packTitle(s.name)}
              </button>
            </li>
          ))}
        </ul>
        <p className="mt-4 text-[12.5px] leading-relaxed text-ink-muted">
          Each skill adds a one-line note to every chat. zWork reads a skill in full only when a task needs it.
        </p>
        {shownNote && (
          <p role="alert" className="mt-4 rounded-xl border border-error/20 bg-error/10 px-3.5 py-2.5 text-[12.5px] leading-relaxed text-error">{shownNote}</p>
        )}
      </div>
    </section>
  );
}

/** One skill's page: what it does, exactly what it tells zWork, and Add or Remove. */
function SkillDetail({
  skill,
  backLabel,
  onBack,
  onChanged,
  onRemove,
  onAsk,
}: {
  skill: StoreSkill;
  backLabel: string;
  onBack: () => void;
  onChanged: () => Promise<void>;
  onRemove: (name: string) => Promise<boolean>;
  onAsk: (prompt: string) => void;
}) {
  const [detail, setDetail] = useState<StoreSkillDetail | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busy, setBusy] = useState<"adding" | "updating" | "removing" | null>(null);
  const [confirmDialog, confirm] = useConfirm();
  const [error, setError] = useState<string | null>(null);

  async function load() {
    setLoadError(null);
    try {
      setDetail(await api.skillStoreDetail(skill.id));
    } catch (e: any) {
      setLoadError(friendlyStoreError(String(e?.message ?? e)));
    }
  }

  useEffect(() => {
    void load();
  }, [skill.id]);

  const title = skill.title ?? humanize(detail?.name ?? skill.name);
  const installed = detail?.installed;

  async function add(updating = false) {
    if (updating) {
      const ok = await confirm({
        title: `Update ${title}?`,
        body: "Updating replaces this skill's files. Changes made to them since you added it will be lost." + (detail?.flags?.length ? " The new version's programs are flagged below." : ""),
        confirmLabel: "Update",
      });
      if (!ok) return;
    }
    setBusy(updating ? "updating" : "adding");
    setError(null);
    try {
      await api.skillStoreInstall(skill.id);
      await Promise.all([onChanged(), load()]);
    } catch (e: any) {
      setError(friendlyStoreError(String(e?.message ?? e), title));
    } finally {
      setBusy(null);
    }
  }

  async function remove() {
    if (!detail) return;
    setBusy("removing");
    try {
      if (await onRemove(detail.name)) await load();
    } finally {
      setBusy(null);
    }
  }

  let action: React.ReactNode = null;
  if (detail) {
    if (installed?.from_store && installed.update) {
      action = (
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={!!busy} onClick={() => void remove()}>Remove</Button>
          <Button variant="primary" disabled={!!busy} onClick={() => void add(true)} icon={busy === "updating" ? <Loader2 className="animate-spin" /> : <RefreshCw />}>
            {busy === "updating" ? "Updating" : "Update"}
          </Button>
        </div>
      );
    } else if (installed?.from_store) {
      action = <Button disabled={!!busy} onClick={() => void remove()}>Remove</Button>;
    } else if (installed) {
      action = <Badge tone="success">Already in zWork</Badge>;
    } else {
      action = (
        <Button variant="primary" disabled={!!busy} onClick={() => void add()} icon={busy === "adding" ? <Loader2 className="animate-spin" /> : <Plus />}>
          {busy === "adding" ? "Adding" : "Add to zWork"}
        </Button>
      );
    }
  }

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-paper">
      {confirmDialog}
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto w-full max-w-[760px] px-6 pb-16 pt-6 animate-fade-in">
          <button
            type="button"
            onClick={onBack}
            className="press ring-focus -ml-2 flex items-center gap-1 rounded-lg px-2 py-1 text-[13px] text-ink-muted hover:bg-state-hover hover:text-ink"
          >
            <ChevronLeft className="h-4 w-4" aria-hidden />
            {backLabel}
          </button>

          <header className="mt-5 flex flex-wrap items-center gap-4">
            <SkillDoc name={skill.name} size="lg" />
            <div className="min-w-0 flex-1">
              <h1 className="text-[24px] font-semibold tracking-tight text-ink">{title}</h1>
              <p className="flex flex-wrap items-center gap-3 text-[13px] text-ink-muted">
                {skill.source === OWN_SOURCE ? "Made for zWork" : `Shared by ${skill.source.split("/")[0]} on skills.sh`}
                {installed?.from_store && (installed.update ? <Badge tone="info">Update available</Badge> : <Badge tone="success">Added</Badge>)}
              </p>
            </div>
            {action}
          </header>

          {loadError ? (
            <div className="mt-8">
              <EmptyState compact icon={<BookOpen />} title="Couldn't load this skill" body={loadError} action={<Button onClick={() => void load()}>Try again</Button>} />
            </div>
          ) : !detail ? (
            <div className="flex h-32 items-center justify-center text-ink-muted">
              <Loader2 className="h-4 w-4 animate-spin" />
            </div>
          ) : (
            <>
              <p className="mt-4 max-w-[60ch] text-[14px] leading-relaxed text-ink-soft">{skill.description ?? detail.description}</p>
              {skill.description && skill.description !== detail.description && (
                <p className="mt-2 max-w-[60ch] text-[12.5px] leading-relaxed text-ink-muted">In its own words: {detail.description}</p>
              )}
              {error && (
                <p role="alert" className="mt-4 rounded-xl border border-error/20 bg-error/10 px-3.5 py-2.5 text-[12.5px] leading-relaxed text-error">{error}</p>
              )}

              {installed?.from_store && (
                <div className="mt-5">
                  <Button onClick={() => onAsk(`Use the ${detail.name} skill to help me with `)}>Try it in a chat</Button>
                </div>
              )}

              {detail.scripts > 0 && (
                <div className="mt-6 flex gap-3 rounded-2xl border border-warning/30 bg-warning/10 p-4 text-[13px] leading-relaxed text-ink-soft">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-warning" aria-hidden />
                  <div data-testid="skill-scan">
                    <p>
                      This skill comes with {plural(detail.scripts, "small program")} zWork may run on your computer.{" "}
                      {detail.flags?.length
                        ? `A quick look at ${detail.scripts === 1 ? "it found it" : "them found they"}:`
                        : `A quick look at ${detail.scripts === 1 ? "it" : "them"} found nothing that stood out.`}
                    </p>
                    {!!detail.flags?.length && (
                      <ul className="mt-1.5 list-disc pl-5 text-ink">
                        {detail.flags.map((f) => (
                          <li key={f}>{f === "startup" && detail.scripts === 1 ? "can set itself to start on its own" : (SCAN_FLAG_TEXT[f] ?? f)}</li>
                        ))}
                      </ul>
                    )}
                    <p className="mt-1.5">
                      This is a quick check, not a guarantee{detail.scan_partial ? `, and it only looked at part of ${detail.scripts === 1 ? "it" : "them"}` : ""}. Only add it if you trust who shared it.
                    </p>
                  </div>
                </div>
              )}

              <section className="mt-7">
                <h2 className="text-[15px] font-semibold text-ink">What it tells zWork</h2>
                <p className="mt-1 text-[12.5px] text-ink-muted">zWork reads these instructions whenever a task calls for this skill.</p>
                <div className="mt-3 max-h-[360px] overflow-y-auto whitespace-pre-wrap rounded-2xl border border-line bg-paper-raised p-4 text-[12.5px] leading-relaxed text-ink-soft">
                  {detail.instructions.trim()}
                  {detail.truncated && "\n\n…"}
                </div>
              </section>

              <section className="mt-7">
                <h2 className="text-[15px] font-semibold text-ink">Details</h2>
                <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-[13px]">
                  <dt className="text-ink-muted">Licence</dt>
                  <dd className="text-ink-soft">{detail.license ?? "Not stated"}</dd>
                  <dt className="text-ink-muted">Files</dt>
                  <dd className="text-ink-soft">{plural(detail.files.length, "file")}</dd>
                  {skill.installs ? (
                    <>
                      <dt className="text-ink-muted">Installs</dt>
                      <dd className="text-ink-soft">{skill.installs.toLocaleString()}</dd>
                    </>
                  ) : null}
                  <dt className="text-ink-muted">Source</dt>
                  <dd>
                    <a href={detail.url} target="_blank" rel="noreferrer" className="ring-focus inline-flex items-center gap-1 rounded text-ink-soft underline-offset-2 hover:text-ink hover:underline">
                      {detail.source}
                      <ExternalLink className="h-3 w-3" aria-hidden />
                    </a>
                  </dd>
                </dl>
                <p className="mt-4 text-[12.5px] leading-relaxed text-ink-muted">
                  A skill is mostly written instructions. It doesn't connect zWork to any new apps or accounts, and you can remove it any time.
                </p>
              </section>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
