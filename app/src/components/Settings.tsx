/* Hallmark · genre: modern-minimal · macrostructure: Workbench · design-system: design.md · designed-as-app */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  Eye,
  EyeOff,
  RefreshCw,
  ExternalLink,
  CircleCheck,
  CircleDashed,
  Plus,
  Trash2,
  X,
  Cpu,
  Plug,
  Sliders,
  Brain,
  CircleUser,
  UserRound,
  LogOut,
  ChevronDown,
  ChevronUp,
  Palette,
  Download,
  Search,
  Lock,
  Monitor,
  BarChart3,
  Bell,
  Keyboard,
  Mic,
  BookOpen,
  LifeBuoy,
  Pencil,
} from "lucide-react";
import { cn } from "../lib/cn";
import { useApp, type SettingsSection } from "../lib/store";
import { IS_TAURI, isMacOS } from "../lib/platform";
import { isWebAuthClient, startWebGoogleSignIn } from "../lib/cloud";
import { dragRegionAttrs, onDragMouseDown } from "../lib/drag";
import { searchSettings } from "../lib/settingsSearch";
import { AppearanceSettings, VoiceGlowSelect } from "./AppearanceSettings";
import { fallbackAppVersion, resolveAppVersion } from "../lib/appVersion";
import {
  loadTemplates,
  saveTemplates,
  newTemplateId,
  normalizeTrigger,
  type PromptTemplate,
} from "../lib/templates";
import { IconButton } from "./IconButton";
import { api, IS_WEB, type CatalogModel, type MemoryEntry, type CatalogProvider, type Integration, type RuntimeStatus, type SettingsProfile } from "../lib/api";
import { KeybindRecorder } from "./KeybindRecorder";
import { ChatGptPlan } from "./ChatGptPlan";
import { OtherApps } from "./OtherApps";
import { COMPANION_CREW_KEY, COMPANION_ENABLED, COMPANION_KEY, configureCompanion } from "../lib/companionBus";
import { GlideGroup } from "./Glide";
import { REDO_ONBOARDING_KEY } from "../lib/store";
import { Badge, Button, EmbeddedPage, EmptyState, Fold, RowIconButton, SearchField, Select, Switch, useConfirm } from "./page/Page";
import { AnalyticsPage } from "./AnalyticsPage";
import { ConnectorsPage } from "./ConnectorsPage";
import { SkillsPage } from "./SkillsPage";
import { KeyCombo, shortcutCategories } from "./KeybindingsModal";
import { DICTATION_LANG_KEY, dictationSupported } from "../lib/dictation";
import { WORD_FIXES_KEY } from "../lib/dictationText";
import { notificationsSupported, saveNotifyPrefs, sendNotification, useNotifyPrefs } from "../lib/notify";
import { detectUpdate, installUpdate, isStoreInstall, openReleaseUrl } from "../lib/update";
import { Group, PanelHeader, Row, settingsCard } from "./settings/SettingsParts";
import { ReportProblem } from "./ReportProblem";
import { DesktopControlSteps, HELPER_NAME, useDesktopControl } from "./DesktopControlSetup";

type Section =
  | "profile"
  | "account"
  | "usage"
  | "general"
  | "appearance"
  | "notifications"
  | "shortcuts"
  | "voice"
  | "models"
  | "memory"
  | "computer"
  | "connectors"
  | "skills"
  | "privacy"
  | "help";

const SECTION_META: Record<Section, { title: string; icon: React.ReactNode }> = {
  profile: { title: "Profile", icon: <UserRound className="h-4 w-4" /> },
  account: { title: "Account", icon: <CircleUser className="h-4 w-4" /> },
  usage: { title: "Usage & plan", icon: <BarChart3 className="h-4 w-4" /> },
  general: { title: "General", icon: <Sliders className="h-4 w-4" /> },
  appearance: { title: "Appearance", icon: <Palette className="h-4 w-4" /> },
  notifications: { title: "Notifications", icon: <Bell className="h-4 w-4" /> },
  shortcuts: { title: "Keyboard shortcuts", icon: <Keyboard className="h-4 w-4" /> },
  voice: { title: "Voice", icon: <Mic className="h-4 w-4" /> },
  models: { title: "Models", icon: <Cpu className="h-4 w-4" /> },
  memory: { title: "Memory", icon: <Brain className="h-4 w-4" /> },
  computer: { title: "Computer access", icon: <Monitor className="h-4 w-4" /> },
  connectors: { title: "Connected apps", icon: <Plug className="h-4 w-4" /> },
  skills: { title: "Skills", icon: <BookOpen className="h-4 w-4" /> },
  privacy: { title: "Privacy", icon: <Lock className="h-4 w-4" /> },
  help: { title: "Help & about", icon: <LifeBuoy className="h-4 w-4" /> },
};

/** The nav, in groups. The web app is a plain chat: only appearance and the account apply there. */
const NAV_GROUPS: { label?: string; sections: Section[] }[] = IS_WEB
  ? [{ sections: ["appearance", "account"] }]
  : [
      { label: "You", sections: ["profile", "account", "usage"] },
      { label: "App", sections: ["general", "appearance", "notifications", "shortcuts", "voice"] },
      { label: "AI", sections: ["models", "memory"] },
      { label: "What zWork can use", sections: ["computer", "connectors", "skills"] },
      { label: "Data", sections: ["privacy"] },
      { sections: ["help"] },
    ];

const VISIBLE_SECTIONS: Section[] = NAV_GROUPS.flatMap((g) => g.sections);

/** Where a link from elsewhere in the app lands. AI apps live on the Models page now. */
function toSection(pending: SettingsSection | null): Section | null {
  const s = pending === "integrations" ? "models" : pending === "plan" ? "usage" : pending;
  return s && VISIBLE_SECTIONS.includes(s as Section) ? (s as Section) : null;
}

export function SettingsPage() {
  const settings = useApp((s) => s.settings);
  const providers = useApp((s) => s.providers);
  const integrations = useApp((s) => s.integrations);
  const refreshProviders = useApp((s) => s.refreshProviders);
  const refreshSettings = useApp((s) => s.refreshSettings);
  const refreshIntegrations = useApp((s) => s.refreshIntegrations);
  const refreshMe = useApp((s) => s.refreshMe);
  const saveSettings = useApp((s) => s.saveSettings);
  const setView = useApp((s) => s.setView);

  const hasModels = (providers?.models ?? []).length > 0;
  const consumeSettingsSection = useApp((s) => s.consumeSettingsSection);
  const [section, setSection] = useState<Section>(IS_WEB ? "appearance" : "profile");
  const [query, setQuery] = useState("");

  const refreshSettingsPage = useCallback(async () => {
    // The health poll only matters on desktop (local sidecar readiness). On
    // the web there's no sidecar, and /api/health polls just create console
    // noise.
    if (!IS_WEB) {
      await api.waitForBackend(20).catch(() => {});
    }
    await Promise.all([
      refreshProviders(),
      refreshSettings(),
      refreshIntegrations(),
      refreshMe(),
    ]);
  }, [refreshProviders, refreshSettings, refreshIntegrations, refreshMe]);

  useEffect(() => {
    void refreshSettingsPage();
  }, [refreshSettingsPage]);

  useEffect(() => {
    if (!hasModels && !IS_WEB) setSection("models");
  }, [hasModels]);

  const sections = VISIBLE_SECTIONS;

  // A link from elsewhere (account menu, search, an old page name) can ask for
  // a section while Settings is already open, so this runs on every request.
  const requestedSection = useApp((s) => s.settingsSection);
  useEffect(() => {
    if (!requestedSection) return;
    const pending = toSection(consumeSettingsSection());
    if (pending && sections.includes(pending)) {
      setSection(pending);
      setQuery("");
    }
  }, [requestedSection, consumeSettingsSection, sections]);

  const upsertCustomModel = useApp((s) => s.upsertCustomModel);
  const deleteCustomModel = useApp((s) => s.deleteCustomModel);

  const [focusLabel, setFocusLabel] = useState<string | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const hits = useMemo(
    () => searchSettings(query, sections.map((id) => ({ id, label: SECTION_META[id].title })), !IS_WEB),
    [query, sections],
  );
  const openHit = (hit: { page: Section; detail?: string }) => {
    setSection(hit.page);
    setQuery("");
    setFocusLabel(hit.detail ?? null);
  };

  // After a search pick, scroll to the setting whose label matches and flash it.
  useEffect(() => {
    if (!focusLabel) return;
    const id = requestAnimationFrame(() => {
      const root = contentRef.current;
      if (!root) return;
      const want = focusLabel.toLowerCase();
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      const reveal = (el: Element) => {
        // Scroll only the content pane: scrollIntoView also shifts overflow-hidden ancestors.
        const r = el.getBoundingClientRect(), box = root.getBoundingClientRect();
        root.scrollTo({ top: root.scrollTop + r.top - box.top - (box.height - r.height) / 2, behavior: "smooth" });
        el.classList.remove("setting-flash");
        void (el as HTMLElement).offsetWidth;
        el.classList.add("setting-flash");
      };
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        if (n.textContent?.trim().toLowerCase() !== want) continue;
        const el = n.parentElement!.closest("section > div > div, section, h3, label") ?? n.parentElement!;
        const fold = el.closest("[data-fold][hidden]");
        if (fold) {
          // The setting sits in a closed fold: open it, then scroll on the next frame.
          root.querySelector<HTMLElement>(`[aria-controls="${fold.id}"]`)?.click();
          requestAnimationFrame(() => reveal(el));
        } else reveal(el);
        break;
      }
      setFocusLabel(null);
    });
    return () => cancelAnimationFrame(id);
  }, [focusLabel, section]);

  // Keep the open section's tab in view. In a narrow window the tabs are a
  // strip that scrolls sideways, and a search pick or a link (Profile to
  // Memory) can open a section whose tab is off the edge.
  const navRef = useRef<HTMLElement>(null);
  useEffect(() => {
    if (query) return;
    const nav = navRef.current;
    const tab = nav?.querySelector<HTMLElement>('[aria-current="page"]');
    if (!nav || !tab) return;
    const n = nav.getBoundingClientRect(), t = tab.getBoundingClientRect();
    const pad = 16;
    const dx = t.left < n.left ? t.left - n.left - pad : t.right > n.right ? t.right - n.right + pad : 0;
    const dy = t.top < n.top ? t.top - n.top - pad : t.bottom > n.bottom ? t.bottom - n.bottom + pad : 0;
    if (!dx && !dy) return;
    // Scroll only the strip: scrollIntoView also shifts overflow-hidden ancestors.
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    nav.scrollBy({ left: dx, top: dy, behavior: still ? "auto" : "smooth" });
  }, [section, query]);

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col bg-paper">
      {/* Header — also a window drag region so the pane is movable
          from its own content, not a separate "chin" bar. */}
      <div
        {...dragRegionAttrs()}
        onMouseDown={onDragMouseDown}
        className="flex h-12 shrink-0 items-center justify-between border-b border-edge px-5"
      >
        <div className="flex min-w-0 items-center gap-3" data-no-drag>
          <IconButton
            icon={<ArrowLeft />}
            label="Back to chat"
            size="sm"
            showTooltip={false}
            onClick={() => setView("chat")}
          />
          <h1 className="text-[14px] font-semibold text-ink">Settings</h1>
        </div>
      </div>

      {/* Body — nav is sticky, only content scrolls */}
      <div className="min-h-0 flex-1 flex flex-col lg:flex-row overflow-hidden">
        <div className="mx-auto flex w-full max-w-[1040px] flex-col lg:flex-row gap-0 lg:gap-10 px-0 lg:px-8 py-0 lg:py-6 flex-1 min-h-0">
          {/* Section tabs — a strip above the content that scrolls sideways on narrow
              windows, a sticky column on wide ones. Search first: type what you want
              to change instead of hunting for it. */}
          <nav ref={navRef} className="flex shrink-0 flex-row items-center gap-0 lg:flex-col lg:items-stretch lg:w-[216px] border-b border-line lg:border-b-0 lg:pt-1 lg:pb-2 lg:-mx-1 lg:px-1 overflow-x-auto lg:overflow-y-auto lg:min-h-0">
            <div className="relative shrink-0 px-3 py-2 lg:px-0 lg:pt-0 lg:pb-2">
              <Search className="pointer-events-none absolute left-5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-faint lg:left-2.5 lg:top-[calc(50%-4px)]" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && hits[0]) openHit(hits[0]);
                  if (e.key === "Escape") setQuery("");
                }}
                placeholder="Search settings"
                aria-label="Search settings"
                className="ring-focus h-8 w-44 lg:w-full rounded-lg border border-line bg-paper pl-8 pr-2.5 text-[12.5px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none"
              />
            </div>
            {hits.length === 0 && (
              <p className="px-4 py-3 text-[12px] text-ink-muted lg:px-3 lg:py-2">Nothing matches “{query.trim()}”.</p>
            )}
            {/* A new list each time, so the highlight on a picked search result goes with it. */}
            <GlideGroup key={query ? "hits" : "pages"} className="flex flex-row lg:flex-col lg:gap-0.5" highlightClassName="rounded-md">
              {query
                ? hits.map((hit) => <NavItem key={hit.page} section={hit.page} detail={hit.detail} active={false} onClick={() => openHit(hit)} />)
                : NAV_GROUPS.map((group, gi) => (
                    <div key={gi} className="contents lg:flex lg:flex-col lg:gap-0.5 lg:[&:not(:first-child)]:mt-3">
                      {group.label && (
                        <div className="hidden h-6 items-center px-2 text-[11.5px] font-medium text-ink-muted lg:flex">{group.label}</div>
                      )}
                      {group.sections.filter((key) => sections.includes(key)).map((key) => (
                        <NavItem key={key} section={key} active={section === key} onClick={() => openHit({ page: key })} />
                      ))}
                    </div>
                  ))}
            </GlideGroup>
          </nav>

          {/* Content area — only this scrolls */}
          <div ref={contentRef} className="min-w-0 min-h-0 flex-1 w-full px-5 lg:px-0 py-5 overflow-y-auto" style={{ scrollbarGutter: "stable" }}>
            <div className="mx-auto flex max-w-[720px] flex-col gap-7 pb-10 lg:mx-0">
              {section === "profile" && <ProfilePanel onOpenMemory={() => setSection("memory")} />}
              {section === "account" && <AccountPanel />}
              {section === "usage" && (
                <EmbeddedPage.Provider value={{ title: "Usage & plan", subtitle: "How much of your plan you've used, what you use it for, and what your own keys cost." }}>
                  <AnalyticsPage />
                </EmbeddedPage.Provider>
              )}
              {section === "general" && <GeneralPanel settings={settings} onSave={saveSettings} />}
              {section === "appearance" && <AppearanceSettings />}
              {section === "notifications" && <NotificationsPanel />}
              {section === "shortcuts" && <ShortcutsPanel />}
              {section === "voice" && <VoicePanel />}
              {section === "connectors" && (
                <EmbeddedPage.Provider value={{ title: "Connected apps" }}>
                  <ConnectorsPage />
                </EmbeddedPage.Provider>
              )}
              {section === "skills" && (
                <EmbeddedPage.Provider value={{}}>
                  <SkillsPage />
                </EmbeddedPage.Provider>
              )}
              {section === "help" && <HelpPanel />}
              {section === "computer" && <ComputerPanel />}
              {section === "privacy" && <PrivacyPanel settings={settings} onSave={saveSettings} />}
              {section === "memory" && (
                <MemoryPanel settings={settings} onSave={saveSettings} onOpenProfile={() => setSection("profile")} />
              )}
              {section === "models" && (
                <>
                  <ModelsPanel
                    providers={providers}
                    settings={settings}
                    onUpsert={upsertCustomModel}
                    onDelete={deleteCustomModel}
                    onSaveSettings={saveSettings}
                  >
                    <AiAppsSection
                      integrations={integrations}
                      onRefresh={refreshSettingsPage}
                      settings={settings}
                      onSave={saveSettings}
                    />
                  </ModelsPanel>
                </>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/** One row of the Settings nav: same row as the main sidebar, one sliding hover fill. */
function NavItem({ section, detail, active, onClick }: { section: Section; detail?: string; active: boolean; onClick: () => void }) {
  const meta = SECTION_META[section];
  return (
    <button
      data-glide=""
      type="button"
      onClick={onClick}
      aria-current={active ? "page" : undefined}
      className={cn(
        "press group flex items-center gap-2.5 whitespace-nowrap px-4 py-3 text-left text-[13px] transition-colors lg:rounded-md lg:px-2 lg:py-1.5",
        active
          ? "font-semibold text-ink border-b-2 border-ink lg:border-b-0 lg:bg-state-selected"
          : "text-ink-muted border-b-2 border-transparent hover:text-ink lg:border-b-0",
      )}
    >
      <span className={cn("flex h-5 w-5 shrink-0 items-center justify-center", active ? "text-ink" : "text-ink-muted group-hover:text-ink")}>
        {meta.icon}
      </span>
      <span className="min-w-0">
        <span className="block">{meta.title}</span>
        {detail && <span className="block truncate text-[11.5px] font-normal text-ink-muted">{detail}</span>}
      </span>
    </button>
  );
}

// ---------------- Profile ----------------

const EMPTY_PROFILE: SettingsProfile = { name: "", work: "", about: "", reply_style: "" };

function ProfilePanel({ onOpenMemory }: { onOpenMemory?: () => void }) {
  const settings = useApp((s) => s.settings);
  const saveSettings = useApp((s) => s.saveSettings);
  const saved = settings?.profile ?? EMPTY_PROFILE;
  const [draft, setDraft] = useState<SettingsProfile>(saved);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // A fresh copy from the sidecar replaces the draft only when nothing is being typed.
  const savedKey = JSON.stringify(saved);
  const [baseKey, setBaseKey] = useState(savedKey);
  if (savedKey !== baseKey) {
    setBaseKey(savedKey);
    setDraft(saved);
  }

  const dirty = (Object.keys(EMPTY_PROFILE) as (keyof SettingsProfile)[]).some(
    (k) => draft[k].trim() !== (saved[k] ?? "").trim(),
  );
  const set = (k: keyof SettingsProfile) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setDraft((d) => ({ ...d, [k]: e.target.value }));

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      await saveSettings({ profile: draft });
    } catch {
      setError("Couldn't save your profile. Try again.");
    } finally {
      setSaving(false);
    }
  };

  const currentName = settings?.display_name?.trim();
  const field = "ring-focus block w-full rounded-lg border border-line bg-paper px-3 py-2 text-[13px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none";

  return (
    <>
      <PanelHeader
        title="Profile"
        description="Tell zWork about yourself. It reads this at the start of every chat, so you don't have to explain it each time."
      />

      <section className={cn(settingsCard, "space-y-5 p-5")}>
        <label className="block">
          <span className="mb-1.5 block text-[12.5px] font-medium text-ink">What should zWork call you?</span>
          <input
            value={draft.name}
            onChange={set("name")}
            maxLength={80}
            placeholder={currentName && currentName !== "friend" ? currentName : "Your name"}
            className={field}
          />
          {!saved.name.trim() && currentName && (
            <span className="mt-1.5 block text-[11.5px] text-ink-muted">Right now zWork calls you {currentName}.</span>
          )}
        </label>

        <label className="block">
          <span className="mb-1.5 block text-[12.5px] font-medium text-ink">What do you do?</span>
          <input
            value={draft.work}
            onChange={set("work")}
            maxLength={1500}
            placeholder="For example: nursing student, office manager at a dental clinic"
            className={field}
          />
        </label>

        <label className="block">
          <span className="mb-1.5 block text-[12.5px] font-medium text-ink">What else should zWork know about you?</span>
          <textarea
            value={draft.about}
            onChange={set("about")}
            maxLength={1500}
            rows={4}
            placeholder="Where you work or study, the people and tools you deal with, what you're working toward."
            className={cn(field, "resize-y leading-5")}
          />
        </label>

        <label className="block">
          <span className="mb-1.5 block text-[12.5px] font-medium text-ink">How should zWork reply?</span>
          <textarea
            value={draft.reply_style}
            onChange={set("reply_style")}
            maxLength={1500}
            rows={3}
            placeholder="For example: keep it short, use bullet points, write in British English."
            className={cn(field, "resize-y leading-5")}
          />
        </label>

        <div className="flex items-center justify-between gap-3 border-t border-line-soft pt-4">
          <p className={cn("text-[11.5px]", error ? "text-error" : "text-ink-faint")}>
            {error ?? (dirty ? "Unsaved changes" : "Goes along with your chats to the AI model you use.")}
          </p>
          <div className="flex items-center gap-2">
            {dirty && <Button onClick={() => setDraft(saved)}>Discard</Button>}
            <Button variant="primary" disabled={!dirty || saving} onClick={() => void save()}>
              {saving ? "Saving…" : "Save"}
            </Button>
          </div>
        </div>
      </section>

      {onOpenMemory && (
        <p className="text-[12px] leading-relaxed text-ink-muted">
          zWork also keeps notes it picks up while you work together.{" "}
          <button type="button" onClick={onOpenMemory} className="font-medium text-ink underline-offset-2 hover:underline">
            See what it remembers
          </button>
        </p>
      )}
    </>
  );
}

// ---------------- Models (with inline credentials) ----------------

const EMPTY_MODEL = {
  name: "",
  shape: "auto",
  credential: "anthropic",
  model_id: "",
  base_url_override: "",
};

// Pinned to the top of the provider picker; everything else follows A–Z.
const POPULAR_PROVIDERS = [
  "anthropic",
  "openai",
  "google",
  "openrouter",
  "deepseek",
  "xai",
  "mistral",
  "groq",
  "zai",
  "ollama",
];

// Gateways (OpenRouter & co.) list hundreds of `vendor/model` ids A–Z; surface
// the frontier labs first so the obvious picks aren't buried.
const FEATURED_VENDORS = ["anthropic", "openai", "google", "x-ai", "deepseek", "moonshotai", "z-ai", "qwen", "mistralai"];

function vendorRank(id: string): number {
  const slash = id.indexOf("/");
  if (slash < 0) return 0;
  const i = FEATURED_VENDORS.indexOf(id.slice(0, slash));
  return i < 0 ? FEATURED_VENDORS.length : i;
}

// Pseudo-providers that live outside the models.dev catalog.
const LOCAL_CONFIG = "claude_code";
const CUSTOM_ENDPOINT = "custom";

const PROTOCOLS: Array<{ value: string; label: string }> = [
  { value: "auto", label: "Automatic" },
  { value: "anthropic", label: "Anthropic style" },
  { value: "openai", label: "OpenAI style (chat)" },
  { value: "openai-responses", label: "OpenAI style (newer)" },
  { value: "google", label: "Google style" },
];

const inputClass =
  "block w-full rounded-lg border border-line bg-paper px-3 py-2 text-[12.5px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none";

function formatTokens(n: number): string {
  if (!n) return "";
  if (n >= 1_000_000) return `${+(n / 1_000_000).toFixed(1)}M`;
  return `${Math.round(n / 1000)}k`;
}

function formatPrice(cost: CatalogModel["cost"]): string {
  if (!cost.input && !cost.output) return "free";
  return `$${+cost.input.toFixed(2)} / $${+cost.output.toFixed(2)}`;
}

function ProviderPicker({
  providers,
  value,
  onChange,
}: {
  providers: CatalogProvider[];
  value: string;
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");

  const options = useMemo(() => {
    const rank = (p: CatalogProvider) => {
      const i = POPULAR_PROVIDERS.indexOf(p.id);
      return p.configured ? -100 + Math.max(i, 0) : i >= 0 ? i : 100;
    };
    const q = query.trim().toLowerCase();
    return providers
      .filter((p) => p.supported)
      .filter((p) => !q || p.name.toLowerCase().includes(q) || p.id.includes(q))
      .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
  }, [providers, query]);

  const current = providers.find((p) => p.id === value);
  const label =
    value === LOCAL_CONFIG
      ? "Claude account on this computer"
      : value === CUSTOM_ENDPOINT
        ? "Another provider (your own address)"
        : value === "zwork_router"
          ? "zWork Router (managed)"
          : current?.name || value;

  const pick = (id: string) => {
    onChange(id);
    setOpen(false);
    setQuery("");
  };

  const row = (id: string, name: string, meta: string, configured: boolean) => (
    <li key={id}>
      <button
        type="button"
        onClick={() => pick(id)}
        className={cn(
          "flex w-full items-center justify-between gap-3 rounded-md px-2.5 py-1.5 text-left text-[12.5px] transition-colors",
          id === value ? "bg-state-selected font-medium text-ink" : "text-ink hover:bg-state-hover",
        )}
      >
        <span className="flex min-w-0 items-center gap-2">
          {configured ? (
            <CircleCheck className="h-3.5 w-3.5 shrink-0 text-success" />
          ) : (
            <CircleDashed className="h-3.5 w-3.5 shrink-0 text-ink-faint" />
          )}
          <span className="truncate">{name}</span>
        </span>
        <span className="shrink-0 text-[11px] text-ink-faint">{meta}</span>
      </button>
    </li>
  );

  return (
    <div className="relative">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="ring-focus flex w-full items-center justify-between rounded-lg border border-line bg-paper px-3 py-2 text-left text-[13px] text-ink transition-colors hover:border-line-strong"
      >
        <span className="flex items-center gap-2">
          {current?.configured ? (
            <CircleCheck className="h-3.5 w-3.5 text-success" />
          ) : (
            <CircleDashed className="h-3.5 w-3.5 text-ink-faint" />
          )}
          {label}
        </span>
        <ChevronDown className={cn("h-4 w-4 text-ink-muted transition-transform", open && "rotate-180")} />
      </button>
      {open && (
        <div className="mt-1.5 rounded-xl border border-line bg-paper p-1.5 shadow-sm">
          <div className="flex items-center gap-2 border-b border-line px-2 pb-1.5">
            <Search className="h-3.5 w-3.5 text-ink-faint" />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={`Search ${options.length} providers…`}
              className="w-full bg-transparent py-1 text-[12.5px] text-ink placeholder:text-ink-faint focus:outline-none"
            />
          </div>
          <ul className="mt-1 max-h-64 overflow-y-auto">
            {options.map((p) => row(p.id, p.name, p.keyless ? "local" : `${p.model_count} models`, p.configured))}
            {!query && row(LOCAL_CONFIG, "Claude account on this computer", "no key", false)}
            {!query && row(CUSTOM_ENDPOINT, "Another provider (your own address)", "any address", false)}
            {query && options.length === 0 && (
              <li className="px-2.5 py-2 text-[12px] text-ink-muted">
                No match.{" "}
                <button type="button" className="underline underline-offset-2" onClick={() => pick(CUSTOM_ENDPOINT)}>
                  Use another provider
                </button>
              </li>
            )}
          </ul>
        </div>
      )}
    </div>
  );
}

function ModelsPanel({
  providers,
  settings,
  onUpsert,
  onDelete,
  onSaveSettings,
  children,
}: {
  children?: React.ReactNode;
  providers: ReturnType<typeof useApp.getState>["providers"];
  settings: ReturnType<typeof useApp.getState>["settings"];
  onUpsert: (m: typeof EMPTY_MODEL & { id?: string }) => Promise<void>;
  onDelete: (id: string) => Promise<void>;
  onSaveSettings: (patch: {
    api_keys?: Record<string, string>;
    provider_config?: Record<string, Record<string, string>>;
  }) => Promise<void>;
}) {
  const models = providers?.models ?? [];
  const customModels = settings?.custom_models ?? [];
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState(EMPTY_MODEL);
  const [apiKey, setApiKey] = useState("");
  const [vars, setVars] = useState<Record<string, string>>({});
  const [revealKey, setRevealKey] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [editId, setEditId] = useState<string | undefined>();

  // models.dev catalog: provider list once, model list per selected provider.
  const [catalog, setCatalog] = useState<CatalogProvider[]>([]);
  const [catalogModels, setCatalogModels] = useState<CatalogModel[]>([]);
  // Ollama local-model discovery + pull — the catalog can't know what's installed.
  const [ollamaModels, setOllamaModels] = useState<{ id: string; name: string }[] | null>(null);
  const [ollamaLoading, setOllamaLoading] = useState(false);
  const [ollamaError, setOllamaError] = useState("");
  const [ollamaPullName, setOllamaPullName] = useState("");
  const [ollamaPulling, setOllamaPulling] = useState(false);
  const [ollamaPullProgress, setOllamaPullProgress] = useState("");

  const provider = catalog.find((p) => p.id === form.credential);
  const credStatus = providers?.credentials?.[form.credential];
  const maskedKey = settings?.api_keys?.[form.credential] || "";
  const isLocalConfig = form.credential === LOCAL_CONFIG;
  const isCustom = form.credential === CUSTOM_ENDPOINT || (!provider && !isLocalConfig && form.credential !== "zwork_router");
  const isOllama = form.credential === "ollama";
  const savedVars = settings?.provider_config?.[form.credential] ?? {};

  useEffect(() => {
    if (!showForm || catalog.length) return;
    api.providerCatalog().then((r) => setCatalog(r.providers)).catch(() => setCatalog([]));
  }, [showForm, catalog.length]);

  useEffect(() => {
    setApiKey("");
    setVars({});
    setCatalogModels([]);
    if (!showForm || isLocalConfig || form.credential === CUSTOM_ENDPOINT) return;
    let cancelled = false;
    api
      .providerCatalogModels(form.credential)
      .then((r) => !cancelled && setCatalogModels(r.models))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [form.credential, showForm]);

  useEffect(() => {
    if (!isOllama) {
      setOllamaModels(null);
      setOllamaError("");
      setOllamaPullProgress("");
    } else if (showForm && ollamaModels === null && !ollamaLoading) {
      void loadOllamaModels();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [form.credential, showForm]);

  const loadOllamaModels = async () => {
    setOllamaLoading(true);
    setOllamaError("");
    try {
      const res = await api.ollamaModels(form.base_url_override, apiKey);
      setOllamaError(res.error || "");
      setOllamaModels(res.error ? [] : res.models || []);
    } catch {
      setOllamaError("Couldn't reach Ollama. Is it open on this computer?");
      setOllamaModels([]);
    } finally {
      setOllamaLoading(false);
    }
  };

  const pullOllamaModel = async () => {
    const name = ollamaPullName.trim();
    if (!name || ollamaPulling) return;
    setOllamaPulling(true);
    setOllamaPullProgress("Starting pull…");
    try {
      await api.ollamaPull(name, form.base_url_override, apiKey, (rec) => {
        if (rec.status === "success") {
          setOllamaPullProgress("Done");
        } else if (rec.total && rec.completed != null) {
          const pct = rec.total > 0 ? Math.round((rec.completed / rec.total) * 100) : 0;
          setOllamaPullProgress(`${rec.status} ${pct}%`);
        } else {
          setOllamaPullProgress(rec.status);
        }
      });
      await loadOllamaModels();
      setOllamaPullName("");
      setOllamaPullProgress("");
    } catch (e) {
      setOllamaPullProgress(`Failed: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setOllamaPulling(false);
    }
  };

  // Catalog models filtered by what's typed in the Model ID box.
  const modelMatches = useMemo(() => {
    const q = form.model_id.trim().toLowerCase();
    return catalogModels
      .filter((m) => !q || m.id.toLowerCase().includes(q) || m.name.toLowerCase().includes(q))
      .sort((a, b) => vendorRank(a.id) - vendorRank(b.id))
      .slice(0, 60);
  }, [catalogModels, form.model_id]);
  const exactModel = catalogModels.find((m) => m.id === form.model_id);

  const pickModel = (id: string, name: string) =>
    setForm((f) => {
      const autoNamed = !f.name.trim() || catalogModels.some((m) => m.name === f.name) || f.name === f.model_id;
      return { ...f, model_id: id, name: autoNamed ? name : f.name };
    });

  const startEdit = (id: string) => {
    const m = customModels.find((cm) => cm.id === id);
    if (!m) return;
    setForm({
      name: m.name,
      shape: m.shape || "auto",
      credential: m.credential,
      model_id: m.model_id,
      base_url_override: m.base_url_override,
    });
    setShowAdvanced(Boolean(m.base_url_override) || (m.shape !== "" && m.shape !== "auto"));
    setEditId(id);
    setShowForm(true);
  };

  const needsBaseUrl = isCustom && !form.base_url_override.trim();
  const missingVars = (provider?.vars ?? []).filter((v) => !(vars[v] ?? savedVars[v] ?? "").trim());
  const canSubmit = form.name.trim() && form.model_id.trim() && !needsBaseUrl && missingVars.length === 0;

  const submit = async () => {
    if (!canSubmit) return;
    setBusy(true);
    setError("");
    try {
      const patch: {
        api_keys?: Record<string, string>;
        provider_config?: Record<string, Record<string, string>>;
      } = {};
      if (!isLocalConfig && apiKey.trim()) patch.api_keys = { [form.credential]: apiKey.trim() };
      const changedVars = Object.fromEntries(Object.entries(vars).filter(([, v]) => v.trim()));
      if (Object.keys(changedVars).length) patch.provider_config = { [form.credential]: changedVars };
      if (patch.api_keys || patch.provider_config) await onSaveSettings(patch);
      await onUpsert({ ...form, id: editId });
      setShowForm(false);
      setEditId(undefined);
      setForm(EMPTY_MODEL);
      setApiKey("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err || "Failed to save model"));
    } finally {
      setBusy(false);
    }
  };

  const openNew = () => {
    setShowForm(true);
    setShowAdvanced(false);
    setEditId(undefined);
    setForm(EMPTY_MODEL);
  };

  // "Add custom model" in the chat's model menu lands here with the form open.
  const addModelRequested = useApp((s) => s.addModelRequested);
  const formRef = useRef<HTMLElement>(null);
  const scrollToForm = useRef(false);
  useEffect(() => {
    if (!addModelRequested) return;
    useApp.setState({ addModelRequested: false });
    scrollToForm.current = true;
    openNew();
  }, [addModelRequested]);
  useEffect(() => {
    if (!showForm || !scrollToForm.current) return;
    scrollToForm.current = false;
    formRef.current?.scrollIntoView({ block: "start" });
  }, [showForm]);

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h2 className="text-[17px] font-semibold tracking-tight text-ink">Models</h2>
          <p className="mt-1 text-[13px] leading-5 text-ink-muted">
            zWork picks the right model for each job. Models you add yourself show up here too.
          </p>
        </div>
      </div>

      <ChatGptPlan />
      <OtherApps />

      {/* Synthesized models (the cards above cover the ChatGPT plan and other apps) */}
      {models.filter((m) => m.synthesized && !["chatgpt_plan", "other_app"].includes(m.credential)).map((m) => (
        <div key={m.id} className={cn(settingsCard, "p-4")}>
          <div className="flex items-start justify-between">
            <div>
              <div className="flex items-center gap-2">
                <span className="text-[13.5px] font-semibold text-ink">{m.name}</span>
                <CircleCheck className="h-3.5 w-3.5 text-success" aria-label="Ready" />
                <Badge>Found on this computer</Badge>
              </div>
              <p className="mt-0.5 text-[12px] text-ink-muted">{m.subtitle}</p>
            </div>
          </div>
        </div>
      ))}

      {/* Custom models */}
      {customModels.map((m) => {
        const live = models.find((lm) => lm.id === m.id);
        return (
          <div key={m.id} className={cn(settingsCard, "p-4")}>
            <div className="flex items-start justify-between">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="text-[13.5px] font-semibold text-ink">{m.name}</span>
                  {live?.configured ? (
                    <CircleCheck className="h-3.5 w-3.5 text-success" aria-label="Ready" />
                  ) : (
                    <CircleDashed className="h-3.5 w-3.5 text-ink-faint" aria-label="Not set up yet" />
                  )}
                </div>
                <p className="mt-0.5 truncate text-[12px] text-ink-muted">
                  {live?.subtitle || `${m.credential} · ${m.model_id}`}
                </p>
              </div>
              {/* zWork's own lineup is managed by zWork: nothing to edit. */}
              {m.credential !== "zwork_router" && <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() => startEdit(m.id)}
                  className="press ring-focus rounded-md px-2 py-1 text-[12px] text-ink-muted hover:bg-state-hover hover:text-ink"
                >
                  Edit
                </button>
                <IconButton icon={<Trash2 />} label="Delete" size="sm" onClick={async () => { await onDelete(m.id); }} />
              </div>}
            </div>
          </div>
        );
      })}

      {customModels.length === 0 && models.filter((m) => !m.synthesized).length === 0 && !showForm && (
        <EmptyState
          compact
          icon={<Cpu />}
          title="No models yet"
          body="Sign in to zWork to use its models, or add your own under Advanced."
        />
      )}

      {/* Own models and other accounts stay out of the way until asked for. */}
      <Fold
        title="Advanced"
        hint="Your own models and other accounts"
        open={advancedOpen || showForm}
        // With the form open, the header closes the form (and the fold) so it never does nothing.
        onToggle={() => {
          if (showForm) {
            setShowForm(false);
            setEditId(undefined);
            setAdvancedOpen(false);
          } else setAdvancedOpen((v) => !v);
        }}
      >
      {!showForm && (
        <div className={cn(settingsCard, "flex items-center justify-between gap-4 p-4")}>
          <div>
            <h3 className="text-[13.5px] font-semibold text-ink">Use your own model</h3>
            <p className="mt-0.5 text-[12px] text-ink-muted">Already pay for another AI service? Add it with your key.</p>
          </div>
          <Button icon={<Plus />} onClick={openNew}>
            Add model
          </Button>
        </div>
      )}
      {showForm && (
        <section ref={formRef} className={cn(settingsCard, "scroll-mt-4 p-4")}>
          <div className="mb-3 flex items-center justify-between">
            <h3 className="text-[13.5px] font-semibold text-ink">{editId ? "Edit model" : "Add model"}</h3>
            <IconButton icon={<X />} label="Cancel" size="sm" onClick={() => setShowForm(false)} />
          </div>
          <div className="flex flex-col gap-3">
            <Field label="Provider">
              <ProviderPicker
                providers={catalog}
                value={form.credential}
                onChange={(id) => {
                  setForm((f) => ({ ...f, credential: id, model_id: "", base_url_override: "" }));
                  setShowAdvanced(id === CUSTOM_ENDPOINT);
                }}
              />
              {provider?.doc && (
                <a
                  href={provider.doc}
                  target="_blank"
                  rel="noreferrer"
                  className="mt-1 inline-flex items-center gap-1 text-[11.5px] text-ink-muted hover:text-ink"
                >
                  {provider.name} docs <ExternalLink className="h-3 w-3" />
                </a>
              )}
            </Field>

            {form.credential === "zwork_router" && (
              <p className="rounded-lg border border-warning/20 bg-warning/5 px-3 py-2 text-[12px] leading-5 text-warning">
                zWork Router is managed by zWork and pinned to its hosted lineup.
              </p>
            )}

            {isLocalConfig ? (
              <div className="rounded-lg border border-line bg-paper px-3 py-2 text-[12px] text-ink-muted">
                <span className="inline-flex items-center gap-1.5">
                  {credStatus?.configured ? (
                    <CircleCheck className="h-3.5 w-3.5 text-success" />
                  ) : (
                    <CircleDashed className="h-3.5 w-3.5 text-ink-faint" />
                  )}
                  {credStatus?.configured
                    ? "Using the Claude account already on this computer"
                    : "No Claude account found on this computer. Sign in to Claude first"}
                </span>
              </div>
            ) : (
              <Field
                label={provider?.keyless ? "API key (optional)" : "API key"}
                description={
                  maskedKey
                    ? `Currently stored: ${maskedKey}. Leave blank to keep it.`
                    : credStatus?.source === "env"
                      ? "Found on this computer. Leave blank to use it."
                      : "Stored on this computer. Only ever sent to this provider."
                }
              >
                <div className="flex items-center rounded-lg border border-line bg-paper focus-within:border-line-strong">
                  <input
                    type={revealKey ? "text" : "password"}
                    value={apiKey}
                    onChange={(e) => setApiKey(e.target.value)}
                    placeholder={provider?.keyless ? "Leave blank for a model on this computer" : "Paste your key"}
                    className="block w-full bg-transparent px-3 py-2 font-mono text-[12.5px] text-ink placeholder:text-ink-faint focus:outline-none"
                  />
                  <IconButton
                    icon={revealKey ? <EyeOff /> : <Eye />}
                    size="sm"
                    label={revealKey ? "Hide" : "Reveal"}
                    onClick={() => setRevealKey((v) => !v)}
                    className="mr-1"
                  />
                </div>
              </Field>
            )}

            {form.credential === "zai-coding-plan" && (
              <p className="text-[12px] leading-5 text-ink-muted">
                Use a key made under API Keys → Personal Coding Plan (or Team Coding Plan → My Plan) on z.ai. A
                standard API key bills your z.ai balance instead of the plan, so it stops working once the balance
                is empty.
              </p>
            )}

            {provider?.vars.map((v) => (
              <Field key={v} label={v.replace(/_/g, " ").toLowerCase().replace(/^\w/, (c) => c.toUpperCase())}>
                <input
                  className={cn(inputClass, "font-mono")}
                  placeholder={savedVars[v] || v}
                  value={vars[v] ?? ""}
                  onChange={(e) => setVars((cur) => ({ ...cur, [v]: e.target.value }))}
                />
              </Field>
            ))}

            <Field label="Model" description={catalogModels.length ? "Pick from the list or type the model's name." : "The model's name, as the provider writes it."}>
              <input
                className={cn(inputClass, "font-mono")}
                placeholder={catalogModels[0]?.id || (isOllama ? "llama3.2" : "model-id")}
                value={form.model_id}
                onChange={(e) => setForm((f) => ({ ...f, model_id: e.target.value }))}
              />
              {!isOllama && modelMatches.length > 0 && !exactModel && (
                <ul className="mt-1.5 max-h-56 overflow-y-auto rounded-lg border border-line bg-paper p-1">
                  {modelMatches.map((m) => (
                    <li key={m.id}>
                      <button
                        type="button"
                        onClick={() => pickModel(m.id, m.name)}
                        className="flex w-full items-center justify-between gap-3 rounded-md px-2.5 py-1.5 text-left hover:bg-state-hover"
                      >
                        <span className="min-w-0">
                          <span className="block truncate text-[12.5px] text-ink">{m.name}</span>
                          <span className="block truncate font-mono text-[10.5px] text-ink-faint">{m.id}</span>
                        </span>
                        <span className="flex shrink-0 items-center gap-1.5 text-[10.5px] text-ink-muted">
                          {m.reasoning && <span className="rounded border border-line px-1">reasoning</span>}
                          {m.images && <span className="rounded border border-line px-1">vision</span>}
                          {m.context > 0 && <span>{formatTokens(m.context)}</span>}
                          <span className="font-mono">{formatPrice(m.cost)}</span>
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              {exactModel && (
                <p className="mt-1 text-[11.5px] text-ink-muted">
                  {[
                    exactModel.context && `${formatTokens(exactModel.context)} context`,
                    exactModel.reasoning && "reasoning",
                    exactModel.images && "vision",
                    `${formatPrice(exactModel.cost)} per 1M tokens`,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
              )}
            </Field>

            {isOllama && (
              <div className="space-y-2 rounded-lg border border-line bg-paper px-3 py-2.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[12px] text-ink-muted">
                    {ollamaLoading
                      ? "Detecting installed models…"
                      : ollamaModels === null
                        ? "Models show up here when Ollama is open on this computer."
                        : ollamaModels.length === 0
                          ? ollamaError || "No models found."
                          : `${ollamaModels.length} model${ollamaModels.length === 1 ? "" : "s"} installed. Click one to use it:`}
                  </span>
                  <Button
                    icon={<RefreshCw className={cn(ollamaLoading && "animate-spin")} />}
                    onClick={() => void loadOllamaModels()}
                    disabled={ollamaLoading}
                  >
                    {ollamaLoading ? "Loading…" : "Refresh"}
                  </Button>
                </div>
                {ollamaModels && ollamaModels.length > 0 && (
                  <ul className="flex flex-wrap gap-1.5">
                    {ollamaModels.map((m) => (
                      <li key={m.id}>
                        <button
                          type="button"
                          onClick={() => pickModel(m.id, m.name || m.id)}
                          className={cn(
                            "press rounded-md border px-2 py-1 font-mono text-[11px] transition-colors",
                            form.model_id === m.id
                              ? "border-line-strong bg-state-selected text-ink"
                              : "border-line bg-paper text-ink-muted hover:bg-state-hover hover:text-ink",
                          )}
                        >
                          {m.id}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                <div className="flex items-center gap-1.5 pt-1">
                  <input
                    type="text"
                    value={ollamaPullName}
                    onChange={(e) => setOllamaPullName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void pullOllamaModel();
                      }
                    }}
                    placeholder="Pull a model, e.g. llama3.2"
                    disabled={ollamaPulling}
                    className="h-8 min-w-0 flex-1 rounded-lg border border-line bg-paper px-2.5 font-mono text-[12px] text-ink placeholder:text-ink-faint focus:border-line-strong focus:outline-none disabled:opacity-50"
                  />
                  <Button
                    icon={<Download className={cn(ollamaPulling && "animate-pulse")} />}
                    onClick={() => void pullOllamaModel()}
                    disabled={ollamaPulling || !ollamaPullName.trim()}
                  >
                    {ollamaPulling ? "Pulling…" : "Pull"}
                  </Button>
                </div>
                {ollamaPullProgress && <p className="font-mono text-[11px] text-ink-muted">{ollamaPullProgress}</p>}
                {ollamaError && (
                  <p className="text-[11px] leading-relaxed text-warning">
                    {ollamaError}{" "}
                    <span className="text-ink-faint">Make sure Ollama is installed and open on this computer.</span>
                  </p>
                )}
              </div>
            )}

            <Field label="Display name">
              <input
                className={inputClass}
                placeholder={exactModel?.name || "My model"}
                value={form.name}
                onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))}
              />
            </Field>

            {!isLocalConfig && (
              <div>
                <button
                  type="button"
                  onClick={() => setShowAdvanced((v) => !v)}
                  className="inline-flex items-center gap-1 text-[12px] font-medium text-ink-muted hover:text-ink"
                >
                  <ChevronDown className={cn("h-3.5 w-3.5 transition-transform", !showAdvanced && "-rotate-90")} />
                  More options
                </button>
                {showAdvanced && (
                  <div className="mt-2 flex flex-col gap-3">
                    <Field
                      label={isCustom ? "Address" : "Different address (optional)"}
                      description="Only needed for your own server or a company gateway. Leave blank otherwise."
                    >
                      <input
                        className={cn(inputClass, "font-mono")}
                        placeholder={provider?.base_url || "https://my-gateway.example.com/v1"}
                        value={form.base_url_override}
                        onChange={(e) => setForm((f) => ({ ...f, base_url_override: e.target.value }))}
                      />
                    </Field>
                    <Field label="Connection style" description="Leave on Automatic unless the provider tells you otherwise.">
                      <div className="relative">
                        <select
                          value={form.shape || "auto"}
                          onChange={(e) => setForm((f) => ({ ...f, shape: e.target.value }))}
                          className="ring-focus w-full cursor-pointer appearance-none rounded-lg border border-line bg-paper px-3 py-2 pr-10 text-[13px] text-ink transition-colors hover:border-line-strong focus:border-line-strong focus:outline-none"
                        >
                          {PROTOCOLS.map((p) => (
                            <option key={p.value} value={p.value} className="bg-paper text-ink">
                              {p.label}
                            </option>
                          ))}
                        </select>
                        <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-ink-muted" />
                      </div>
                    </Field>
                  </div>
                )}
              </div>
            )}

            {missingVars.length > 0 && (
              <p className="text-[12px] text-ink-muted">Fill in {missingVars.join(", ")} to use {provider?.name}.</p>
            )}
            {error && (
              <p className="rounded-lg border border-error/30 bg-error/5 px-3 py-2 text-[12px] leading-5 text-error">{error}</p>
            )}
            <div className="flex justify-end pt-1">
              <Button variant="primary" disabled={busy || !canSubmit} onClick={submit}>
                {busy ? "Saving…" : editId ? "Update" : "Add"}
              </Button>
            </div>
          </div>
        </section>
      )}
      {children}
      </Fold>
    </div>
  );
}

// ---------------- AI apps (on the Models page) ----------------

type SaveSettings = (patch: {
  default_model?: string;
  backup_models?: string[];
  use_claude_code_config?: boolean;
  telemetry_enabled?: boolean;
  error_reports_enabled?: boolean;
  learn_from_runs?: boolean;
  privacy_mask?: boolean;
  memory_enabled?: boolean;
}) => Promise<void>;

type SettingsValue = ReturnType<typeof useApp.getState>["settings"];

function AiAppsSection({
  integrations,
  onRefresh,
  settings,
  onSave,
}: {
  integrations: Integration[];
  onRefresh: () => Promise<void>;
  settings: SettingsValue;
  onSave: SaveSettings;
}) {
  const [useClaude, setUseClaude] = useState(!!settings?.use_claude_code_config);
  useEffect(() => setUseClaude(!!settings?.use_claude_code_config), [settings?.use_claude_code_config]);

  return (
    <Group
      title="Accounts on this computer"
      hint="zWork can use AI accounts you already have here, so you don't need a separate key. To connect Gmail, Slack, Drive and others, use Connected apps in Settings."
      action={
        <Button icon={<RefreshCw />} onClick={() => void onRefresh()}>
          Check again
        </Button>
      }
    >
      <Row
        label="Use the API key from Claude Code"
        hint="If Claude Code on this computer has an Anthropic API key in its settings, zWork can use that key for your chats. Anthropic bills it. Your Claude login is never used."
      >
        <Switch
          checked={useClaude}
          onChange={() => {
            const next = !useClaude;
            setUseClaude(next);
            void onSave({ use_claude_code_config: next });
          }}
          label="Use the API key from Claude Code"
        />
      </Row>
      {integrations.map((i) => (
        <Row
          key={i.id}
          label={i.name}
          badge={
            i.can_reuse_credentials ? (
              <Badge tone="success">Connected</Badge>
            ) : (
              <Badge>{i.detected ? "Found" : "Not installed"}</Badge>
            )
          }
          hint={
            <>
              {i.detail || "Not found on this computer."}
            </>
          }
        >
          {i.id === "claude_code" && i.detected && (
            <a
              href="https://docs.anthropic.com/en/docs/claude-code"
              target="_blank"
              rel="noreferrer"
              className="press ring-focus inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-line bg-paper px-3 text-[12.5px] font-medium text-ink transition-colors hover:bg-state-hover"
            >
              Docs <ExternalLink className="h-3 w-3" />
            </a>
          )}
        </Row>
      ))}
      {integrations.length === 0 && (
        <div className="py-2">
          <EmptyState compact icon={<Plug />} title="No AI apps found on this computer" />
        </div>
      )}
    </Group>
  );
}

// ---------------- General ----------------

function GeneralPanel({ settings, onSave }: { settings: SettingsValue; onSave: SaveSettings }) {
  const providers = useApp((s) => s.providers);
  const models = providers?.models ?? [];
  const [defaultModel, setDefaultModel] = useState(settings?.default_model ?? "");
  useEffect(() => setDefaultModel(settings?.default_model ?? ""), [settings?.default_model]);

  return (
    <>
      <PanelHeader title="General" description="How zWork starts, how new chats start, and what the sidebar shows." />

      <Group title="Chats">
        <Row label="Default model" hint="The AI model new chats start with. You can switch in any chat.">
          <Select
            label="Default model"
            value={defaultModel}
            onChange={(v) => {
              setDefaultModel(v);
              void onSave({ default_model: v });
            }}
          >
            {models.map((m) => (
              <option key={m.id} value={m.id} className="bg-paper text-ink">
                {m.name}
              </option>
            ))}
          </Select>
        </Row>
        <BackupModelsRow settings={settings} onSave={onSave} defaultModel={defaultModel} />
      </Group>

      {IS_TAURI && <StartupGroup />}

      <SidebarGroup />

      <TemplatesSection />

      {COMPANION_ENABLED && IS_TAURI && !IS_WEB && (
        <Group title="Desktop companion">
          <CompanionRows />
          <GlobalShortcutRow />
        </Group>
      )}
    </>
  );
}

const MAX_BACKUPS = 5;

/** Models zWork tries, in order, when the chosen one is out of credit or busy. */
function BackupModelsRow({ settings, onSave, defaultModel }: { settings: SettingsValue; onSave: SaveSettings; defaultModel: string }) {
  const models = useApp((s) => s.providers?.models) ?? [];
  const openSettings = useApp((s) => s.openSettings);
  const saved = settings?.backup_models;
  const [backups, setBackups] = useState<string[]>(saved ?? []);
  useEffect(() => setBackups(saved ?? []), [saved]);

  const byId = new Map(models.map((m) => [m.id, m]));
  // A model the person removed since has no name to show, and the chosen
  // model can't back itself up; saving drops both.
  const shown = backups.filter((id) => byId.has(id) && id !== defaultModel);
  // Another app on this computer only answers when it's picked by hand.
  const addable = models.filter((m) => m.configured && m.credential !== "other_app" && m.id !== defaultModel && !shown.includes(m.id));

  const save = (next: string[]) => {
    setBackups(next);
    void onSave({ backup_models: next });
  };
  const move = (i: number, by: number) => {
    const next = [...shown];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    save(next);
  };

  return (
    <Row
      stack
      label="Backup models"
      hint="If the model you picked is out of credit or busy, zWork asks these instead, in this order. A note on the reply says when one stepped in."
    >
      {shown.length > 0 && (
        <ol aria-label="Backup models" className="divide-y divide-line-soft rounded-xl border border-line">
          {shown.map((id, i) => {
            const name = byId.get(id)?.name ?? id;
            return (
              <li key={id} className="flex items-center gap-2 py-1 pl-3 pr-1">
                <span className="w-4 shrink-0 text-[12px] tabular-nums text-ink-muted">{i + 1}</span>
                <span className="min-w-0 flex-1 truncate text-[13px] text-ink" title={name}>
                  {name}
                </span>
                <IconButton
                  icon={<ChevronUp />}
                  label={`Move ${name} up`}
                  showTooltip={false}
                  disabled={i === 0}
                  className="disabled:cursor-not-allowed disabled:opacity-40"
                  onClick={() => move(i, -1)}
                />
                <IconButton
                  icon={<ChevronDown />}
                  label={`Move ${name} down`}
                  showTooltip={false}
                  disabled={i === shown.length - 1}
                  className="disabled:cursor-not-allowed disabled:opacity-40"
                  onClick={() => move(i, 1)}
                />
                <IconButton
                  icon={<X />}
                  label={`Remove ${name}`}
                  showTooltip={false}
                  onClick={() => save(shown.filter((x) => x !== id))}
                />
              </li>
            );
          })}
        </ol>
      )}
      {shown.length >= MAX_BACKUPS ? (
        <p className="text-[12px] text-ink-muted">That's the most you can add. Remove one to pick another.</p>
      ) : addable.length > 0 ? (
        <Select
          label="Add a backup model"
          value=""
          onChange={(v) => {
            if (v) save([...shown, v]);
          }}
        >
          <option value="" disabled className="bg-paper text-ink">
            Add a backup model…
          </option>
          {addable.map((m) => (
            <option key={m.id} value={m.id} className="bg-paper text-ink">
              {m.name}
            </option>
          ))}
        </Select>
      ) : (
        <p className="text-[12px] text-ink-muted">
          Connect another model in{" "}
          <button type="button" onClick={() => openSettings("models")} className="font-medium text-ink underline-offset-2 hover:underline">
            Models
          </button>{" "}
          {shown.length === 0 ? "to use it as a backup." : "to add more."}
        </p>
      )}
    </Row>
  );
}

function StartupGroup() {
  const [atLogin, setAtLogin] = useState<boolean | null>(null);
  useEffect(() => {
    void api.getLaunchAtLogin().then(setAtLogin).catch(() => setAtLogin(false));
  }, []);
  return (
    <Group title="Start up">
      <Row label="Open zWork when you log in" hint="It starts in the background, so scheduled tasks run on time.">
        <Switch
          checked={!!atLogin}
          disabled={atLogin === null}
          label="Open zWork when you log in"
          onChange={() => {
            const next = !atLogin;
            setAtLogin(next);
            void api.setLaunchAtLogin(next).catch(() => setAtLogin(!next));
          }}
        />
      </Row>
    </Group>
  );
}

function SidebarGroup() {
  const pref = useApp((s) => s.showFinance);
  const setShowFinance = useApp((s) => s.setShowFinance);
  const hasFinanceChats = useApp((s) => s.chatSummaries.some((c) => c.crew_id === "finance"));
  const shown = pref ?? hasFinanceChats;
  return (
    <Group title="Sidebar">
      <Row label="Show Finance" hint="Your money crew: budgets, bills and receipts. Off until you use it.">
        <Switch checked={shown} label="Show Finance" onChange={() => setShowFinance(!shown)} />
      </Row>
    </Group>
  );
}

function HelpPanel() {
  return (
    <>
      <PanelHeader title="Help & about" description="Updates, the version you have, and help when something goes wrong." />
      {IS_TAURI && <UpdatesGroup />}
      <HelpSection />
    </>
  );
}

function UpdatesGroup() {
  type State =
    | { phase: "idle" | "checking" | "latest" }
    | { phase: "available"; card: NonNullable<Awaited<ReturnType<typeof detectUpdate>>> }
    | { phase: "installing"; card: NonNullable<Awaited<ReturnType<typeof detectUpdate>>> }
    | { phase: "error"; message: string };
  const [state, setState] = useState<State>({ phase: "idle" });
  const [fromStore, setFromStore] = useState(false);
  useEffect(() => void isStoreInstall().then(setFromStore), []);

  const check = async () => {
    setState({ phase: "checking" });
    try {
      const card = await detectUpdate(await resolveAppVersion());
      setState(card ? { phase: "available", card } : { phase: "latest" });
    } catch {
      setState({ phase: "error", message: "Couldn't check. Check your internet connection and try again." });
    }
  };

  const install = async (card: NonNullable<Awaited<ReturnType<typeof detectUpdate>>>) => {
    setState({ phase: "installing", card });
    const result = await installUpdate(card).catch((e: unknown) => ({ ok: false as const, message: String(e) }));
    if (result.ok) return; // zWork restarts, or the download page is open.
    if (card.source === "github") {
      await openReleaseUrl(card.releaseUrl).catch(() => {});
      setState({ phase: "available", card });
    } else {
      setState({ phase: "error", message: result.message });
    }
  };

  const hint =
    state.phase === "checking"
      ? "Checking…"
      : state.phase === "latest"
        ? "You have the latest version."
        : state.phase === "available"
          ? `Version ${state.card.latestVersion} is ready.`
          : state.phase === "installing"
            ? `Installing ${state.card.latestVersion}. zWork restarts when it's done.`
            : state.phase === "error"
              ? <span className="text-error">{state.message}</span>
              : "zWork also checks by itself every few hours.";

  if (fromStore) {
    return (
      <Group title="Updates">
        <Row label="zWork updates" hint="The Microsoft Store keeps zWork up to date." />
      </Group>
    );
  }

  return (
    <Group title="Updates">
      <Row label="zWork updates" hint={hint}>
        {state.phase === "available" ? (
          <>
            <Button onClick={() => void openReleaseUrl(state.card.releaseUrl)}>What's new</Button>
            <Button variant="primary" onClick={() => void install(state.card)}>Install</Button>
          </>
        ) : (
          <Button disabled={state.phase === "checking" || state.phase === "installing"} onClick={() => void check()}>
            Check for updates
          </Button>
        )}
      </Row>
    </Group>
  );
}

function NotificationsPanel() {
  const prefs = useNotifyPrefs();
  const [tested, setTested] = useState<"sent" | "failed" | null>(null);
  const rows: { key: "done" | "needsYou" | "scheduled"; label: string; hint: string }[] = [
    { key: "done", label: "When a task finishes", hint: "So you can switch to something else while zWork works." },
    { key: "needsYou", label: "When zWork needs your OK", hint: "A question for you, or an action it won't take without asking." },
    { key: "scheduled", label: "Scheduled task results", hint: "Something new in your Inbox from a task that ran on its own." },
  ];
  return (
    <>
      <PanelHeader
        title="Notifications"
        description="zWork lets you know only while you're in another app. When you're looking at it, the chat and the Inbox already tell you."
      />
      {!notificationsSupported ? (
        <EmptyState compact icon={<Bell />} title="Notifications are part of the desktop app" />
      ) : (
        <>
          <Group title="Let me know">
            {rows.map((r) => (
              <Row key={r.key} label={r.label} hint={r.hint}>
                <Switch checked={prefs[r.key]} label={r.label} onChange={() => saveNotifyPrefs({ [r.key]: !prefs[r.key] })} />
              </Row>
            ))}
          </Group>
          <Group title="How">
            <Row label="Play a sound" hint="Uses your computer's notification sound.">
              <Switch checked={prefs.sound} label="Play a sound" onChange={() => saveNotifyPrefs({ sound: !prefs.sound })} />
            </Row>
            <Row
              label="Send a test"
              hint={
                tested === "sent"
                  ? isMacOS()
                    ? "Sent. Nothing showed up? Allow zWork in System Settings › Notifications."
                    : "Sent. Nothing showed up? Allow zWork in your computer's notification settings."
                  : tested === "failed"
                    ? <span className="text-error">That didn't work. Allow zWork in your computer's notification settings.</span>
                    : "Check that notifications reach you."
              }
            >
              <Button
                onClick={() =>
                  void sendNotification("zWork", "Notifications are on. This is what they look like.")
                    .then(() => setTested("sent"))
                    .catch(() => setTested("failed"))
                }
              >
                Test
              </Button>
            </Row>
          </Group>
        </>
      )}
    </>
  );
}

function ShortcutsPanel() {
  const categories = shortcutCategories(isMacOS());
  return (
    <>
      <PanelHeader title="Keyboard shortcuts" description="Ways to get around zWork without the mouse." />
      {COMPANION_ENABLED && IS_TAURI && !IS_WEB && (
        <Group title="From any app">
          <GlobalShortcutRow />
        </Group>
      )}
      {categories.map((cat) => (
        <Group key={cat.title} title={cat.title}>
          {cat.shortcuts.map((sc) => (
            <Row key={sc.desc} label={sc.desc} hint={sc.note}>
              <KeyCombo keys={sc.keys} />
            </Row>
          ))}
        </Group>
      ))}
    </>
  );
}

const SPOKEN_LANGUAGES: { value: string; label: string }[] = [
  { value: "", label: "Same as this computer" },
  { value: "en-US", label: "English (US)" },
  { value: "en-GB", label: "English (UK)" },
  { value: "es-ES", label: "Spanish" },
  { value: "fr-FR", label: "French" },
  { value: "de-DE", label: "German" },
  { value: "it-IT", label: "Italian" },
  { value: "pt-BR", label: "Portuguese (Brazil)" },
  { value: "nl-NL", label: "Dutch" },
  { value: "zh-CN", label: "Chinese (Mandarin)" },
  { value: "ja-JP", label: "Japanese" },
  { value: "ko-KR", label: "Korean" },
  { value: "hi-IN", label: "Hindi" },
];

function VoicePanel() {
  const [lang, setLang] = useState(() => {
    try {
      return window.localStorage.getItem(DICTATION_LANG_KEY) ?? "";
    } catch {
      return "";
    }
  });
  const [fixes, setFixes] = useState(() => {
    try {
      return window.localStorage.getItem(WORD_FIXES_KEY) ?? "";
    } catch {
      return "";
    }
  });
  return (
    <>
      <PanelHeader title="Voice" description="Talk instead of typing: hold the microphone in the message box while you speak, or tap it to start and stop. Nothing is sent until you press Send." />
      {!dictationSupported && (
        <Notice icon={<Mic className="h-4 w-4" />} title="Dictation isn't available on this computer">
          Typing works as usual. The microphone button stays hidden.
        </Notice>
      )}
      <Group title="Dictation">
        <Row label="Spoken language" hint="The language you speak when dictating.">
          <Select
            label="Spoken language"
            value={lang}
            onChange={(v) => {
              setLang(v);
              try {
                if (v) window.localStorage.setItem(DICTATION_LANG_KEY, v);
                else window.localStorage.removeItem(DICTATION_LANG_KEY);
              } catch {}
            }}
          >
            {SPOKEN_LANGUAGES.map((l) => (
              <option key={l.value} value={l.value} className="bg-paper text-ink">
                {l.label}
              </option>
            ))}
          </Select>
        </Row>
        <Row
          stack
          label="Word fixes"
          hint="Names and words zWork keeps getting wrong. One per line: what it writes, then -> and what you meant."
        >
          <textarea
            aria-label="Word fixes"
            value={fixes}
            onChange={(e) => {
              setFixes(e.target.value);
              try {
                window.localStorage.setItem(WORD_FIXES_KEY, e.target.value);
              } catch {}
            }}
            rows={3}
            spellCheck={false}
            placeholder={"Jon -> John\nzee work -> zWork"}
            className={cn(inputClass, "ring-focus resize-y leading-5")}
          />
        </Row>
        <Row label="Voice glow" hint="The light around the message box while you dictate. Match theme is rainbow on plain themes and the accent on colored ones.">
          <VoiceGlowSelect />
        </Row>
      </Group>
    </>
  );
}

function HelpSection() {
  const setOnboardingDone = useApp((s) => s.setOnboardingDone);
  const [appVersion, setAppVersion] = useState(fallbackAppVersion());
  const [backendVersion, setBackendVersion] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void resolveAppVersion().then((version) => {
      if (!cancelled) setAppVersion(version);
    });
    void api
      .health()
      .then((h) => {
        if (!cancelled && h?.version) setBackendVersion(h.version);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <Group title="Help">
      <Row label="Guides" hint="Common jobs, step by step.">
        <a href="https://tryzwork.app/guides" target="_blank" rel="noopener noreferrer" className={linkButton}>
          Open <ExternalLink className="h-3 w-3" />
        </a>
      </Row>
      {!IS_WEB && <ProblemRow />}
      {!IS_WEB && <RuntimeRow />}
      <Row
        label="Welcome screen"
        hint="Pick a first job and a look again. Your chats, models and settings stay as they are."
      >
        <Button
          onClick={() => {
            window.sessionStorage.setItem(REDO_ONBOARDING_KEY, "1");
            setOnboardingDone(false);
          }}
        >
          Redo onboarding
        </Button>
      </Row>
      <Row
        label="Version"
        hint="zWork has two parts, and both should show the same number. If they differ after an update, quit zWork completely and open it again."
      >
        <span className="inline-flex items-center gap-1.5 text-[12px] text-ink-muted">
          <span>app</span>
          <span className="font-mono">{appVersion}</span>
          <span className="text-ink-faint">·</span>
          <span>engine</span>
          <span className="font-mono">{backendVersion ?? "…"}</span>
        </span>
      </Row>
    </Group>
  );
}

// ---------------- Computer access ----------------

function ComputerPanel() {
  const extensionConnected = useApp((s) => s.extensionConnected);
  const extensionOutdated = useApp((s) => s.extensionOutdated);
  const extensionUpdate = useApp((s) => s.extensionUpdate);
  const checkBrowserBridge = useApp((s) => s.checkBrowserBridge);
  const autoApproveDestructive = useApp((s) => s.autoApproveDestructive);
  const setAutoApproveDestructive = useApp((s) => s.setAutoApproveDestructive);
  const [pairing, setPairing] = useState<{ code: string; extension_dir: string | null } | null>(null);
  const [pairBusy, setPairBusy] = useState(false);
  const [pairError, setPairError] = useState("");
  // zWork updates an old extension by itself; only a failed update asks the person for a step.
  const extensionUpdating = extensionUpdate === "updating";
  const extensionCurrent = !!extensionConnected && !extensionOutdated;
  const extensionNeedsHand = !!extensionConnected && extensionOutdated && !extensionUpdating;
  const browserBadge =
    extensionConnected === null && !extensionUpdating ? null : (
      <Badge tone={extensionCurrent ? "success" : "neutral"}>
        {extensionCurrent
          ? "Connected"
          : extensionUpdating
            ? "Updating"
            : extensionNeedsHand
              ? "Needs an update"
              : "Not connected"}
      </Badge>
    );
  const showExtensionFolder = () =>
    api.extensionFolder().then((r) => (r.extension_dir ? api.openFile(r.extension_dir, true) : null)).catch(() => {});
  const showPairCode = async () => {
    setPairBusy(true);
    setPairError("");
    try {
      const res = await api.extensionPairCode();
      setPairing(res);
      // A spent code goes away so the button can make a fresh one.
      setTimeout(() => setPairing((p) => (p?.code === res.code ? null : p)), res.expires_in * 1000);
    } catch (e) {
      setPairError(e instanceof Error ? e.message : "Couldn't make a code. Try again.");
    } finally {
      setPairBusy(false);
    }
  };

  useEffect(() => {
    if (IS_WEB) return;
    checkBrowserBridge();
    const interval = setInterval(checkBrowserBridge, 2000);
    window.addEventListener("focus", checkBrowserBridge);
    return () => {
      clearInterval(interval);
      window.removeEventListener("focus", checkBrowserBridge);
    };
  }, [checkBrowserBridge]);

  return (
    <>
      <PanelHeader
        title="Computer access"
        description="What zWork may do on this computer, and when it stops to ask you first."
      />

      {/* Only macOS asks for permissions; Windows and Linux need none. */}
      {!IS_WEB && isMacOS() && <DesktopControlGroup />}

      <Group title="Your browser">
        <Row
          label="Chrome extension"
          badge={browserBadge}
          hint={
            extensionCurrent
              ? "zWork can work in your Chrome, where you're already signed in."
              : extensionUpdating
                ? "zWork is updating its Chrome extension. This takes a few seconds."
                : extensionNeedsHand
                  ? extensionUpdate === "other_copy"
                    ? "Chrome loads zWork from a different folder than the one zWork keeps up to date, so it can't update itself."
                    : "This copy of the extension is too old to update itself, so it needs one update by hand."
                  : "Optional. Lets zWork work in your own Chrome, where you're already signed in, and puts a zWork chat next to any page. Without it, zWork uses its own browser."
          }
        >
          {extensionConnected === false && !extensionUpdating && !pairing && (
            <Button onClick={showPairCode} disabled={pairBusy}>
              Connect Chrome
            </Button>
          )}
          {extensionUpdating && <RefreshCw aria-hidden className="h-4 w-4 animate-spin text-ink-muted motion-reduce:animate-none" />}
        </Row>
        {extensionNeedsHand && (
          <div className="py-3.5" data-testid="extension-update-step">
            {extensionUpdate === "other_copy" ? (
              <>
                <p className="text-[12px] leading-5 text-ink-soft">
                  In Chrome, go to <span className="font-medium text-ink">chrome://extensions</span> and click Remove on
                  zWork. Then drag this folder onto that page and connect again here. Updates are automatic after that.
                </p>
                <Button className="mt-2.5" onClick={showExtensionFolder}>
                  Show the folder
                </Button>
              </>
            ) : (
              <p className="text-[12px] leading-5 text-ink-soft">
                In Chrome, go to <span className="font-medium text-ink">chrome://extensions</span> and click the reload
                arrow on zWork. This page notices by itself, and later updates are automatic.
              </p>
            )}
          </div>
        )}
        {pairError && <p className="py-3 text-[11.5px] text-error">{pairError}</p>}
        {pairing && !extensionConnected && (
          <div className="space-y-3 py-3.5">
            <ol className="list-decimal space-y-2 pl-4 text-[12px] leading-relaxed text-ink-muted marker:text-ink-faint">
              <li>
                In Chrome, go to chrome://extensions and turn on Developer mode (top right). Then drag the zWork
                extension folder onto that page.
                {pairing.extension_dir && (
                  <Button
                    className="ml-0 mt-1.5 block"
                    onClick={() => api.openFile(pairing.extension_dir!, true).catch(() => {})}
                  >
                    Show the folder
                  </Button>
                )}
              </li>
              <li>Click the zWork button in Chrome's toolbar and type this code:</li>
            </ol>
            <div className="pl-4 text-[22px] font-semibold tabular-nums tracking-[0.25em] text-ink">{pairing.code}</div>
            <p className="pl-4 text-[11.5px] text-ink-muted">
              The code works for 10 minutes. When Chrome connects, this turns to Connected.
            </p>
          </div>
        )}
      </Group>

      <Group title="Safety">
        <Row
          label="Skip the check before risky actions"
          hint="zWork normally stops and asks before anything that can't be undone, like deleting a folder or wiping a disk. Turn this on only if you want it to go ahead without asking. Keep it off unless you're sure."
        >
          <Switch
            checked={autoApproveDestructive}
            onChange={() => setAutoApproveDestructive(!autoApproveDestructive)}
            label="Skip the check before risky actions"
          />
        </Row>
      </Group>
    </>
  );
}

function DesktopControlGroup() {
  const { status, ready, setStatus } = useDesktopControl();
  return (
    <Group
      title="Desktop control"
      hint={
        ready
          ? undefined
          : `To work in your other apps, zWork needs your OK in macOS once. System Settings lists it as ${HELPER_NAME}.`
      }
    >
      <div data-testid="desktop-control">
        {ready ? (
          <Row
            label="Desktop control is on"
            badge={<Badge tone="success">On</Badge>}
            hint="zWork can use your apps and see your screen when a task needs it."
          />
        ) : (
          <DesktopControlSteps status={status} onStatus={setStatus} />
        )}
        {status?.driver_ok && (
          <p className="pb-3.5 text-[11.5px] leading-relaxed text-ink-muted" data-testid="old-cuadriver-note">
            If System Settings also lists "CuaDriver", it's left over from an earlier zWork and does nothing now.
            Select it and click the minus button to remove it.
          </p>
        )}
      </div>
    </Group>
  );
}

function Notice({ icon, title, children }: { icon: React.ReactNode; title: string; children: React.ReactNode }) {
  return (
    <div className="py-3">
      <div className="flex items-start gap-2.5 rounded-lg border border-warning/30 bg-warning/5 px-3 py-2.5">
        <span className="mt-0.5 shrink-0 text-warning [&_svg]:h-4 [&_svg]:w-4">{icon}</span>
        <div className="min-w-0 flex-1">
          <div className="text-[12px] font-medium text-ink">{title}</div>
          <p className="mt-0.5 text-[11.5px] leading-relaxed text-ink-muted">{children}</p>
        </div>
      </div>
    </div>
  );
}

// ---------------- Privacy ----------------

const linkButton =
  "press ring-focus inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-line bg-paper px-3 text-[12.5px] font-medium text-ink transition-colors hover:bg-state-hover";

function PrivacyPanel({ settings, onSave }: { settings: SettingsValue; onSave: SaveSettings }) {
  const [telemetryEnabled, setTelemetryEnabled] = useState(!!settings?.telemetry_enabled);
  useEffect(() => setTelemetryEnabled(!!settings?.telemetry_enabled), [settings?.telemetry_enabled]);
  const [errorReports, setErrorReports] = useState(settings?.error_reports_enabled !== false);
  useEffect(() => setErrorReports(settings?.error_reports_enabled !== false), [settings?.error_reports_enabled]);
  const [privacyMask, setPrivacyMask] = useState(settings?.privacy_mask !== false);
  useEffect(() => setPrivacyMask(settings?.privacy_mask !== false), [settings?.privacy_mask]);
  const [cleared, setCleared] = useState<"done" | "failed" | null>(null);

  const clearCache = () => {
    try {
      localStorage.removeItem("zwork:cached-chats");
      localStorage.removeItem("zwork:cached-summaries");
      localStorage.removeItem("zwork:cache-version");
      setCleared("done");
    } catch {
      setCleared("failed");
    }
  };

  return (
    <>
      <PanelHeader
        title="Privacy"
        description="Your chats and files are kept on this computer. To get an answer, zWork sends your message and whatever the job needs to the AI model you use."
      />

      <Group title="Your data">
        <Row
          label="Share usage stats"
          hint="How often zWork is opened and which screens get used, so we know what to improve. Linked to your account when you're signed in. Never your messages, replies, file names, keys, or screenshots."
        >
          <Switch
            checked={telemetryEnabled}
            onChange={() => {
              const next = !telemetryEnabled;
              setTelemetryEnabled(next);
              void onSave({ telemetry_enabled: next });
            }}
            label="Share usage stats"
          />
        </Row>
        <Row
          label="Send error reports"
          hint="When something breaks, like a model that stops answering or a crash, zWork tells us what went wrong so we can fix it. Never your messages, file names, or keys."
        >
          <Switch
            checked={errorReports}
            onChange={() => {
              const next = !errorReports;
              setErrorReports(next);
              void onSave({ error_reports_enabled: next });
            }}
            label="Send error reports"
          />
        </Row>
        <Row
          label="Hide keys and card numbers from AI models"
          hint="Before a message leaves this computer, zWork swaps the API keys, access tokens, card numbers and social security numbers it recognizes for stand-ins like [[card-1]], then puts the real ones back in the reply. zWork can still use them for you, and the AI company doesn't see them. It can miss some, so check before sharing anything sensitive."
        >
          <Switch
            checked={privacyMask}
            onChange={() => {
              const next = !privacyMask;
              setPrivacyMask(next);
              void onSave({ privacy_mask: next });
            }}
            label="Hide keys and card numbers from AI models"
          />
        </Row>
        <LearnRows on={!!settings?.learn_from_runs} onSave={onSave} />
        <Row
          label="What passes through zWork"
          hint="With zWork's own models, your messages and what they need from your files go through our server, and we keep a copy of that text until you ask us to delete it. With your own AI key or a model on this computer, they never reach us."
        />
        <Row
          label="Clear saved copy of chats"
          hint={
            cleared === "done"
              ? "Cleared. Your chats are still there."
              : cleared === "failed"
                ? <span className="text-error">Couldn't clear it. Try again.</span>
                : "zWork keeps a copy of your chat list to show while it starts up. Clearing it doesn't delete any chats."
          }
        >
          <Button onClick={clearCache} disabled={cleared === "done"}>
            {cleared === "done" ? "Cleared" : "Clear"}
          </Button>
        </Row>
      </Group>

      <Group title="Policies">
        <Row label="Privacy Policy" hint="What zWork receives, how long we keep it, and how to have it deleted.">
          <a href="https://tryzwork.app/privacy" target="_blank" rel="noopener noreferrer" className={linkButton}>
            Open <ExternalLink className="h-3 w-3" />
          </a>
        </Row>
        <Row label="Terms of Service" hint="The rules for using zWork.">
          <a href="https://tryzwork.app/terms" target="_blank" rel="noopener noreferrer" className={linkButton}>
            Open <ExternalLink className="h-3 w-3" />
          </a>
        </Row>
      </Group>
    </>
  );
}

/** "Learn from chats that went well": off by default. The notes are a plain
 *  file on this computer the user can open, edit or delete (lessons.rs). */
function LearnRows({ on, onSave }: { on: boolean; onSave: SaveSettings }) {
  const [confirmNode, askFirst] = useConfirm();
  const [learn, setLearn] = useState(on);
  useEffect(() => setLearn(on), [on]);
  const [status, setStatus] = useState<{ path: string; count: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const refresh = useCallback(() => {
    api.lessonsStatus().then(setStatus, () => setStatus(null));
  }, []);
  useEffect(refresh, [refresh, learn]);

  const show = async () => {
    if (!status) return;
    setError(null);
    try {
      await api.openFile(status.path, true);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't show the file.");
    }
  };

  const remove = async () => {
    const ok = await askFirst({
      title: "Delete what zWork learned?",
      body: "zWork forgets the notes it saved from your chats. Your chats stay.",
      confirmLabel: "Delete",
    });
    if (!ok) return;
    setError(null);
    try {
      await api.clearLessons();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Couldn't delete it. Try again.");
    }
    refresh();
  };

  const count = status?.count ?? 0;
  return (
    <>
      {confirmNode}
      <Row
        label="Learn from chats that went well"
        hint="When a task works out and you carry on without complaining, zWork notes what you asked and which steps it took, and tries those steps first next time you ask something similar. Notes keep the first words of your request, minus passwords and keys it can spot, and never what's in your files or on web pages. They're kept on this computer."
      >
        <Switch
          checked={learn}
          onChange={() => {
            const next = !learn;
            setLearn(next);
            void onSave({ learn_from_runs: next });
          }}
          label="Learn from chats that went well"
        />
      </Row>
      {(learn || count > 0) && (
        <Row
          label="What zWork learned"
          hint={
            error ? (
              <span className="text-error">{error}</span>
            ) : count === 0 ? (
              "Nothing yet."
            ) : count === 1 ? (
              "1 note. You can read it, change it or delete it."
            ) : (
              `${count} notes. You can read them, change them or delete them.`
            )
          }
        >
          <Button onClick={show} disabled={count === 0}>
            Show the file
          </Button>
          <Button onClick={remove} disabled={count === 0}>
            Delete
          </Button>
        </Row>
      )}
    </>
  );
}

// ---------------- Desktop companion ----------------

function CompanionRows() {
  const crew = useApp((s) => s.crew);
  const fetchCrew = useApp((s) => s.fetchCrew);
  const [on, setOn] = useState(() => localStorage.getItem(COMPANION_KEY) !== "off");
  const [crewId, setCrewId] = useState(() => localStorage.getItem(COMPANION_CREW_KEY) || "");
  useEffect(() => {
    void fetchCrew();
  }, [fetchCrew]);
  const apply = (nextOn: boolean, nextCrew: string) => {
    setOn(nextOn);
    setCrewId(nextCrew);
    void configureCompanion(nextOn, nextCrew);
  };

  return (
    <>
      <Row
        label="Show a companion on your desktop"
        hint="A small crewmate that floats over your other apps. Click it to chat, drag it anywhere, and it lets you know when a task is done."
      >
        <Switch checked={on} onChange={() => apply(!on, crewId)} label="Show a companion on your desktop" />
      </Row>
      {on && crew.length > 1 && (
        <Row label="Who it is" hint="New chats you start from the companion go to this crewmate.">
          <Select label="Who it is" value={crewId || crew[0].id} onChange={(v) => apply(true, v)}>
            {crew.map((m) => (
              <option key={m.id} value={m.id} className="bg-paper text-ink">
                {m.name}
              </option>
            ))}
          </Select>
        </Row>
      )}
    </>
  );
}

// ---------------- Global Shortcut ----------------

const OVERLAY_SHORTCUT_KEY = "zwork:overlay-shortcut";

function GlobalShortcutRow() {
  const [shortcut, setShortcut] = useState<string>(() => {
    return localStorage.getItem(OVERLAY_SHORTCUT_KEY) || "Control+Alt+Space";
  });
  const [error, setError] = useState<string | null>(null);

  // On mount, sync the stored shortcut with the Tauri backend
  useEffect(() => {
    if (!IS_TAURI || IS_WEB) return;
    (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        // Re-register whatever we have stored so the backend is in sync
        await invoke("register_overlay_shortcut", { shortcutStr: shortcut });
      } catch (e) {
        console.warn("Failed to sync overlay shortcut:", e);
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleChange = async (newShortcut: string) => {
    if (!IS_TAURI || IS_WEB) return;
    setError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("register_overlay_shortcut", { shortcutStr: newShortcut });
      setShortcut(newShortcut);
      if (newShortcut) {
        localStorage.setItem(OVERLAY_SHORTCUT_KEY, newShortcut);
      } else {
        localStorage.removeItem(OVERLAY_SHORTCUT_KEY);
      }
    } catch (e) {
      console.error("Failed to register overlay shortcut:", e);
      setError("That shortcut is taken or can't be used. Try a different one.");
    }
  };

  return (
    <div className="py-3.5">
      <KeybindRecorder
        label="Keyboard shortcut"
        description={`Opens the companion's chat from any app, even when zWork isn't in front. Press it again to close. Use ${isMacOS() ? "⌘, ⌃, ⌥ or ⇧" : "Ctrl, Alt or Shift"} plus one other key.`}
        value={shortcut}
        onChange={handleChange}
      />
      {error && <p className="mt-1.5 text-[11.5px] text-error">{error}</p>}
    </div>
  );
}

// ---------------- Memory ----------------

const MEMORY_KINDS = [
  { id: "preference", label: "Preference" },
  { id: "person", label: "Person" },
  { id: "decision", label: "Decision" },
  { id: "plan", label: "Plan" },
  { id: "fact", label: "Fact" },
] as const;

function memoryKindLabel(kind: string) {
  const known = MEMORY_KINDS.find((k) => k.id === kind);
  if (known) return known.label;
  return kind ? kind.charAt(0).toUpperCase() + kind.slice(1) : "Fact";
}

function memorySourceLabel(source: string) {
  switch (source) {
    case "you": return "Added by you";
    case "chat": return "From a chat";
    case "scheduled job": return "From a scheduled job";
    case "meeting": return "From a meeting";
    case "earlier memory": return "From before";
    default: return source ? `From ${source}` : "";
  }
}

function memoryDate(iso: string) {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString(undefined, sameYear ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" });
}

/** The note as plain text for the list: no headings, list marks, [category] tags or [[link]] brackets. */
function memoryPreview(body: string) {
  return body
    .split("\n")
    .filter((l) => !/^\s*#/.test(l))
    .map((l) => l.replace(/^\s*[-*]\s+(\[[^\]]*\]\s+)?/, "").replace(/\[\[([^\]]+)\]\]/g, "$1").trim())
    .filter(Boolean)
    .join(" ");
}

/** Title, kind and text of one memory; used to add one and to edit one in place. */
function MemoryForm({
  initial,
  saveLabel,
  onSave,
  onCancel,
}: {
  initial: { title: string; body: string; kind: string };
  saveLabel: string;
  onSave: (m: { title: string; body: string; kind: string }) => Promise<void>;
  onCancel: () => void;
}) {
  const [title, setTitle] = useState(initial.title);
  const [body, setBody] = useState(initial.body);
  const [kind, setKind] = useState(initial.kind || "fact");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const kinds = MEMORY_KINDS.some((k) => k.id === kind) ? MEMORY_KINDS : [...MEMORY_KINDS, { id: kind, label: memoryKindLabel(kind) }];

  const submit = async () => {
    if (!title.trim() && !body.trim()) return;
    setSaving(true);
    setError(null);
    try {
      await onSave({ title: title.trim() || body.trim().slice(0, 80), body: body.trim(), kind });
    } catch {
      setError("Couldn't save it. Try again.");
      setSaving(false);
    }
  };

  return (
    <form
      className="space-y-2.5 py-3.5"
      onSubmit={(e) => { e.preventDefault(); void submit(); }}
      onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); onCancel(); } }}
    >
      <div className="flex gap-2">
        <input
          autoFocus
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="What to remember, in a few words"
          aria-label="Title"
          maxLength={200}
          className={cn(inputClass, "ring-focus min-w-0 flex-1")}
        />
        <select
          value={kind}
          onChange={(e) => setKind(e.target.value)}
          aria-label="Kind"
          className={cn(inputClass, "ring-focus w-auto shrink-0 pr-7")}
        >
          {kinds.map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
        </select>
      </div>
      <textarea
        value={body}
        onChange={(e) => setBody(e.target.value)}
        rows={3}
        placeholder="Details (optional)"
        aria-label="Details"
        className={cn(inputClass, "ring-focus resize-y leading-5")}
      />
      <div className="flex items-center justify-end gap-2">
        {error && <p role="alert" className="mr-auto text-[11.5px] text-error">{error}</p>}
        <Button onClick={onCancel}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={saving || (!title.trim() && !body.trim())}>
          {saving ? "Saving…" : saveLabel}
        </Button>
      </div>
    </form>
  );
}

function MemoryPanel({
  settings,
  onSave,
  onOpenProfile,
}: {
  settings: SettingsValue;
  onSave: SaveSettings;
  onOpenProfile: () => void;
}) {
  const [entries, setEntries] = useState<MemoryEntry[] | null>(null);
  const [folder, setFolder] = useState("");
  const [loadFailed, setLoadFailed] = useState(false);
  const [on, setOn] = useState(settings?.memory_enabled !== false);
  useEffect(() => setOn(settings?.memory_enabled !== false), [settings?.memory_enabled]);
  const [editing, setEditing] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [query, setQuery] = useState("");
  const [actionError, setActionError] = useState<string | null>(null);
  const [confirmDialog, confirm] = useConfirm();

  const load = useCallback(async () => {
    try {
      const r = await api.getMemory();
      setEntries(r.entries);
      setFolder(r.folder);
      setLoadFailed(false);
    } catch {
      setLoadFailed(true);
    }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const toggle = () => {
    const next = !on;
    setOn(next);
    void onSave({ memory_enabled: next }).catch(() => setOn(!next));
  };

  const remove = async (e: MemoryEntry) => {
    const ok = await confirm({
      title: "Forget this memory?",
      body: `zWork will stop using “${e.title}” in your chats. This can't be undone.`,
      confirmLabel: "Forget",
    });
    if (!ok) return;
    try {
      await api.deleteMemory(e.id);
      setEntries((list) => list?.filter((x) => x.id !== e.id) ?? null);
      setActionError(null);
    } catch {
      setActionError("Couldn't forget that memory. Try again.");
    }
  };

  const forgetAll = async () => {
    const ok = await confirm({
      title: "Forget everything?",
      body: "Every saved memory is deleted from this computer. Your chats stay. This can't be undone.",
      confirmLabel: "Forget everything",
    });
    if (!ok) return;
    try {
      await api.deleteMemory();
      setEntries([]);
      setEditing(null);
      setActionError(null);
    } catch {
      setActionError("Couldn't forget your memories. Try again.");
    }
  };

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!entries || !q) return entries ?? [];
    return entries.filter((e) => `${e.title}\n${e.body}\n${e.kind}\n${e.tags.join(" ")}`.toLowerCase().includes(q));
  }, [entries, query]);
  const count = entries?.length ?? 0;

  return (
    <>
      <PanelHeader
        title="Memory"
        description="What zWork remembers between chats: how you like things done, the people you work with, and what you've decided. It's kept on this computer, and goes to the AI model you use when it helps with an answer."
      />

      <Group>
        <Row
          label="Remember things between chats"
          hint={
            on
              ? "After each reply, zWork notes anything worth keeping. You can also say “remember that…” in a chat."
              : "Off. zWork won't save anything new or use what it saved. Your saved memories stay below until you delete them."
          }
        >
          <Switch checked={on} onChange={toggle} label="Remember things between chats" />
        </Row>
      </Group>

      <Group
        title="Saved memories"
        hint={entries && count > 0 ? `${count} saved` : undefined}
        action={
          !adding && entries ? (
            <Button icon={<Plus />} onClick={() => { setAdding(true); setEditing(null); }}>Add memory</Button>
          ) : undefined
        }
        className={cn(!adding && entries?.length === 0 && "hidden")}
      >
        {adding && (
          <MemoryForm
            initial={{ title: "", body: "", kind: "preference" }}
            saveLabel="Add"
            onCancel={() => setAdding(false)}
            onSave={async (m) => {
              const { entry } = await api.addMemory(m);
              setEntries((list) => [entry, ...(list ?? [])]);
              setAdding(false);
            }}
          />
        )}
        {count > 6 && (
          <div className="py-2.5">
            <SearchField value={query} onChange={setQuery} placeholder="Search memories" />
          </div>
        )}
        {shown.map((e) =>
          editing === e.id ? (
            <MemoryForm
              key={e.id}
              initial={{ title: e.title, body: e.body, kind: e.kind }}
              saveLabel="Save"
              onCancel={() => setEditing(null)}
              onSave={async (m) => {
                const { entry } = await api.updateMemory({ id: e.id, ...m });
                setEntries((list) => list?.map((x) => (x.id === e.id ? entry : x)) ?? null);
                setEditing(null);
              }}
            />
          ) : (
            <div key={e.id} className="group flex items-start gap-3 py-3" data-memory-id={e.id}>
              <div className="min-w-0 flex-1">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="truncate text-[13px] font-medium text-ink" title={e.title}>{e.title}</span>
                  <Badge>{memoryKindLabel(e.kind)}</Badge>
                </div>
                {memoryPreview(e.body) && memoryPreview(e.body) !== e.title && (
                  <p className="mt-0.5 line-clamp-2 break-words text-[12px] leading-relaxed text-ink-muted">{memoryPreview(e.body)}</p>
                )}
                <p className="mt-1 text-[11.5px] tabular-nums text-ink-muted">
                  {[memorySourceLabel(e.source), memoryDate(e.updated)].filter(Boolean).join(" · ")}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-0.5">
                <RowIconButton label={`Edit “${e.title}”`} className="text-ink-muted" onClick={() => { setEditing(e.id); setAdding(false); }}>
                  <Pencil />
                </RowIconButton>
                <RowIconButton label={`Forget “${e.title}”`} className="text-ink-muted hover:text-error" onClick={() => void remove(e)}>
                  <Trash2 />
                </RowIconButton>
              </div>
            </div>
          ),
        )}
        {entries && count > 0 && shown.length === 0 && (
          <p className="py-4 text-[12.5px] text-ink-muted">No memories match “{query.trim()}”.</p>
        )}
      </Group>

      {loadFailed && !entries && (
        <div className={cn(settingsCard, "flex items-center justify-between gap-4 px-4 py-3.5")}>
          <p className="text-[12.5px] text-ink-muted">Couldn't load your memories. Check that zWork is running, then try again.</p>
          <Button onClick={() => void load()}>Try again</Button>
        </div>
      )}

      {entries?.length === 0 && !adding && (
        <EmptyState
          compact
          icon={<Brain />}
          title="Nothing remembered yet"
          body="Tell zWork “remember that…” in any chat, or add something yourself."
          action={<Button icon={<Plus />} onClick={() => setAdding(true)}>Add memory</Button>}
        />
      )}

      {actionError && <p role="alert" className="text-[12px] text-error">{actionError}</p>}

      {entries && (
        <Group title="Your memory files">
          <Row
            label="Kept as notes on this computer"
            hint={
              <>
                One text file per memory, in <span className="break-all font-mono text-[11px]">{folder}</span>. Edits you make
                there show up here.
              </>
            }
          >
            {IS_TAURI && folder && (
              <Button onClick={() => void api.openFile(folder, true).catch(() => setActionError("Couldn't open the folder."))}>
                Show folder
              </Button>
            )}
          </Row>
          {count > 0 && (
            <Row label="Forget everything" hint="Deletes every saved memory. Your chats stay.">
              <Button variant="danger" onClick={() => void forgetAll()}>Forget everything</Button>
            </Row>
          )}
        </Group>
      )}

      <p className="text-[12px] leading-relaxed text-ink-muted">
        To change your name or how zWork replies,{" "}
        <button type="button" onClick={onOpenProfile} className="ring-focus rounded font-medium text-ink underline-offset-2 hover:underline">
          edit your profile
        </button>
        .
      </p>
      {confirmDialog}
    </>
  );
}

// ---------------- Templates ----------------

function TemplatesSection() {
  const [templates, setTemplates] = useState<PromptTemplate[]>(() => loadTemplates());
  const [showForm, setShowForm] = useState(false);
  const [editId, setEditId] = useState<string | null>(null);
  const [trigger, setTrigger] = useState("");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);

  const persist = (next: PromptTemplate[]) => {
    setTemplates(next);
    saveTemplates(next);
  };

  const resetForm = () => {
    setEditId(null);
    setTrigger("");
    setTitle("");
    setBody("");
    setError(null);
    setShowForm(false);
  };

  const startEdit = (tpl: PromptTemplate) => {
    setEditId(tpl.id);
    setTrigger(tpl.trigger);
    setTitle(tpl.title);
    setBody(tpl.body);
    setError(null);
    setShowForm(true);
  };

  const submit = () => {
    const cleanTrigger = normalizeTrigger(trigger);
    const cleanTitle = title.trim();
    if (!cleanTrigger || !cleanTitle || !body) return;
    const conflict = templates.find(
      (t) => t.trigger === cleanTrigger && t.id !== editId,
    );
    if (conflict) {
      setError(`You already have a template called /${cleanTrigger}.`);
      return;
    }
    if (editId) {
      persist(
        templates.map((t) =>
          t.id === editId
            ? { ...t, trigger: cleanTrigger, title: cleanTitle, body }
            : t,
        ),
      );
    } else {
      persist([
        ...templates,
        { id: newTemplateId(), trigger: cleanTrigger, title: cleanTitle, body },
      ]);
    }
    resetForm();
  };

  const remove = (id: string) => {
    persist(templates.filter((t) => t.id !== id));
    if (editId === id) resetForm();
  };

  return (
    <Group
      title="Prompt templates"
      hint={
        <>
          Saved prompts you can drop into a chat by typing <code className="font-mono text-[11.5px]">/</code> and the
          template's name.
        </>
      }
      action={
        <Button
          icon={<Plus />}
          onClick={() => {
            if (showForm && !editId) {
              resetForm();
            } else {
              setEditId(null);
              setTrigger("");
              setTitle("");
              setBody("");
              setError(null);
              setShowForm(true);
            }
          }}
        >
          New template
        </Button>
      }
    >
      {templates.length === 0 && !showForm && (
        <p className="py-3.5 text-[12.5px] text-ink-muted">No templates yet.</p>
      )}
      {templates.map((tpl) => (
        <div key={tpl.id} className="flex items-start justify-between gap-2 py-3">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="text-[13px] font-medium text-ink">{tpl.title}</span>
              <span className="rounded-full border border-line px-1.5 py-px font-mono text-[10.5px] text-ink-muted">
                /{tpl.trigger}
              </span>
            </div>
            <p className="mt-1 truncate text-[11.5px] text-ink-muted">
              {tpl.body.replace(/\s+/g, " ").trim().slice(0, 120)}
            </p>
          </div>
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => startEdit(tpl)}
              className="press ring-focus rounded-md px-2 py-1 text-[12px] text-ink-muted hover:bg-state-hover hover:text-ink"
            >
              Edit
            </button>
            <IconButton icon={<Trash2 />} label="Delete" size="sm" onClick={() => remove(tpl.id)} />
          </div>
        </div>
      ))}

      {showForm && (
        <div className="py-4">
          <div className="mb-2 flex items-center justify-between">
            <h4 className="text-[12.5px] font-semibold text-ink">{editId ? "Edit template" : "New template"}</h4>
            <IconButton icon={<X />} label="Cancel" size="sm" onClick={resetForm} />
          </div>
          <div className="flex flex-col gap-3">
            <Field label="Name" description="Lowercase letters, numbers and dashes. You type /name in a chat to use it.">
              <input
                value={trigger}
                onChange={(e) => setTrigger(e.target.value)}
                placeholder="summarize"
                className={cn(inputClass, "font-mono")}
              />
            </Field>
            <Field label="Title">
              <input
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="Summarize"
                className={inputClass}
              />
            </Field>
            <Field label="Text" description="What goes into the message box when you pick this template.">
              <textarea
                value={body}
                onChange={(e) => setBody(e.target.value)}
                rows={6}
                placeholder="Summarize the following clearly and briefly…"
                className={cn(inputClass, "resize-y leading-5")}
              />
            </Field>
            {error && <p className="text-[12px] text-error">{error}</p>}
            <div className="flex items-center justify-end gap-2">
              <Button onClick={resetForm}>Cancel</Button>
              <Button
                variant="primary"
                onClick={submit}
                disabled={!normalizeTrigger(trigger) || !title.trim() || !body}
              >
                {editId ? "Save" : "Create"}
              </Button>
            </div>
          </div>
        </div>
      )}
    </Group>
  );
}

// ---------------- Account ----------------

function AccountPanel() {
  const user = useApp((s) => s.user);
  const isLoadingAuth = useApp((s) => s.isLoadingAuth);
  const signInWithGoogle = useApp((s) => s.signInWithGoogle);
  const signOut = useApp((s) => s.signOut);
  const deleteAccount = useApp((s) => s.deleteAccount);
  const [error, setError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [confirmDialog, askFirst] = useConfirm();

  const handleDelete = async () => {
    if (!user) return;
    const plan = { free: "", pro: "Pro", max: "Max" }[user.tier ?? "free"];
    const sure = await askFirst({
      title: "Delete your account?",
      body: [
        `This can't be undone. Your account, ${IS_WEB ? "" : "web "}chats, group messages and connected apps are removed from zWork's servers.`,
        plan && `Your ${plan} plan ends right away. To use what you've paid for, cancel it under Manage billing first and delete your account once it ends.`,
        !IS_WEB && "Files and chats on this computer stay.",
      ].filter(Boolean).join(" "),
      confirmLabel: "Delete account",
    });
    if (!sure) return;
    setDeleteError(null);
    setDeleting(true);
    try {
      await deleteAccount();
    } catch {
      setDeleteError("Couldn't delete your account. Try again, or write to privacy@tryzwork.app and we'll do it for you.");
    } finally {
      setDeleting(false);
    }
  };

  const handleSignIn = async () => {
    // Web build: the desktop invoke("begin_desktop_auth") path doesn't exist
    // in a browser — navigate to the Better Auth Google OAuth flow instead.
    if (isWebAuthClient()) {
      startWebGoogleSignIn();
      return;
    }
    setError(null);
    try {
      await signInWithGoogle();
    } catch {
      setError("Couldn't sign you in. Try again.");
    }
  };

  return (
    <>
      <PanelHeader title="Account" description="Sign in with Google to use zWork's own models." />

      <section className={cn(settingsCard, "p-4")}>
        {user ? (
          <div className="flex items-center justify-between gap-4">
            <div className="flex min-w-0 items-center gap-3">
              {user.picture && <img src={user.picture} alt="" className="h-10 w-10 rounded-full" />}
              <div className="min-w-0">
                <p className="truncate text-[14px] font-medium text-ink">{user.name}</p>
                <p className="truncate text-[12px] text-ink-muted">{user.email}</p>
              </div>
            </div>
            <Button icon={<LogOut />} onClick={signOut}>
              Sign out
            </Button>
          </div>
        ) : (
          <button
            type="button"
            disabled={isLoadingAuth}
            onClick={handleSignIn}
            className="press ring-focus inline-flex h-10 w-full items-center justify-center gap-2 rounded-lg border border-line bg-paper px-4 text-[13px] font-medium text-ink transition-colors hover:bg-state-hover disabled:cursor-not-allowed disabled:opacity-40"
          >
            <svg className="h-4 w-4" viewBox="0 0 24 24">
              <path
                fill="currentColor"
                d="M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92c-.26 1.37-1.04 2.53-2.21 3.31v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.09z"
              />
              <path
                fill="currentColor"
                d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"
              />
              <path
                fill="currentColor"
                d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z"
              />
              <path
                fill="currentColor"
                d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z"
              />
            </svg>
            {isLoadingAuth ? "Signing in…" : "Sign in with Google"}
          </button>
        )}
        {error && <p className="mt-3 text-[12px] text-error">{error}</p>}
      </section>

      {user && (
        <Group>
          <Row
            label="Delete account"
            hint={
              <>
                Ends your plan and removes what zWork's servers hold about you.
                {deleteError && <span role="alert" className="mt-1 block text-ink">{deleteError}</span>}
              </>
            }
          >
            <Button onClick={handleDelete} disabled={deleting}>
              {deleting ? "Deleting…" : "Delete account"}
            </Button>
          </Row>
        </Group>
      )}
      {confirmDialog}
    </>
  );
}

// ---------------- Primitives ----------------

function Field({
  label,
  description,
  children,
}: {
  label: string;
  description?: string;
  children: React.ReactNode;
}) {
  return (
    <div>
      <div className="mb-1.5 flex items-baseline justify-between">
        <span className="text-[12.5px] font-medium text-ink">{label}</span>
      </div>
      {children}
      {description && (
        <p className="mt-1.5 text-[11.5px] text-ink-muted">{description}</p>
      )}
    </div>
  );
}

/** Tells the zWork team what went wrong, with the error logs (no chat text, no keys). */
function ProblemRow() {
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return (
    <Row
      label="Report a problem"
      hint={error ? <span role="alert" className="text-ink">{error}</span> : "Something not working, or missing? Tell the zWork team."}
    >
      <Button
        onClick={() => {
          setError(null);
          api.openLogFolder().catch((e) => setError(e instanceof Error ? e.message : "Couldn't open the log folder."));
        }}
      >
        Open log folder
      </Button>
      <Button variant="primary" onClick={() => setOpen(true)}>Report</Button>
      {open && <ReportProblem where="help" onClose={() => setOpen(false)} />}
    </Row>
  );
}

/** Python + Node that zWork installs for itself, so office files, skills and
 *  `npx` / `uvx` connectors work without the user installing developer tools. */
function RuntimeRow() {
  const [status, setStatus] = useState<RuntimeStatus | null>(null);

  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const r = await api.runtimeStatus();
        if (cancelled) return;
        setStatus(r.status);
        if (r.status.state === "installing") timer = setTimeout(poll, 1500);
      } catch {
        /* sidecar restarting — the next open of Settings re-polls */
      }
    };
    void poll();
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
    };
  }, []);

  if (!status || status.state === "unsupported") return null;

  const retry = async () => {
    const r = await api.runtimeInstall().catch(() => null);
    if (r) setStatus(r.status);
    // Pick up progress from here.
    const tick = async () => {
      const s = await api.runtimeStatus().catch(() => null);
      if (!s) return;
      setStatus(s.status);
      if (s.status.state === "installing") setTimeout(tick, 1500);
    };
    setTimeout(tick, 800);
  };

  let detail: string;
  switch (status.state) {
    case "ready":
      detail = "Ready to use.";
      break;
    case "installing":
      detail = `${status.step}…`;
      break;
    case "failed":
      detail = "Setup didn't finish. Check your internet connection and try again.";
      break;
    default:
      detail = "Not set up yet.";
  }

  const badge =
    status.state === "ready" ? (
      <Badge tone="success">Ready</Badge>
    ) : status.state === "failed" ? (
      <Badge tone="error">Didn't finish</Badge>
    ) : status.state === "installing" ? (
      <Badge tone="warning">Setting up</Badge>
    ) : (
      <Badge>Not set up</Badge>
    );

  return (
    <Row
      label="Office file support"
      badge={badge}
      hint={
        <>
          What zWork needs to create Word, Excel, PowerPoint and PDF files.{" "}
          <span className={status.state === "failed" ? "text-error" : undefined} title={status.state === "failed" ? status.error : undefined}>{detail}</span>
        </>
      }
    >
      {(status.state === "failed" || status.state === "missing") && (
        <Button onClick={() => void retry()}>{status.state === "failed" ? "Try again" : "Set up"}</Button>
      )}
    </Row>
  );
}
