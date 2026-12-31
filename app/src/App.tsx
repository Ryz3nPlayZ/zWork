import { Suspense, lazy, useEffect, useLayoutEffect, useRef, useState, type ComponentType, type ReactNode } from "react";
import { CheckCircle2, ExternalLink, X, AlertTriangle, PanelLeft, Search } from "lucide-react";
import { Sidebar } from "./components/Sidebar";
import { Landing } from "./components/Landing";
import { IconButton } from "./components/IconButton";
import { syncTeamModels, useApp } from "./lib/store";
import { consumeInstalledUpdateNotice, detectUpdate, installUpdate, openReleaseUrl, type UpdateCardState, type UpdateProgress } from "./lib/update";
import { cn } from "./lib/cn";
import { dragRegionAttrs, onDragMouseDown } from "./lib/drag";
import { hasTrafficLights, IS_TAURI, modShortcut, usesIntegratedTitleBar } from "./lib/platform";
import { api, IS_WEB } from "./lib/api";
import { JoinFromLink } from "./components/crew/JoinFromLink";
import { TrayRecorder } from "./components/meetings/TrayRecorder";
import { COMPANION_ENABLED, startCompanionBridge } from "./lib/companionBus";
import { watchInbox } from "./lib/notify";
import { loadZoom, applyZoom, zoomIn, zoomOut, zoomReset } from "./lib/zoom";
import { useTranslucencyPref, nativeVibrancySupported } from "./lib/translucency";
import { recordTelemetry, setTelemetryEnabled, startTelemetrySession, stopTelemetrySession } from "./lib/telemetry";
import { fallbackAppVersion, resolveAppVersion } from "./lib/appVersion";
import { fetchCloudSession, onCloudAuthChanged, handleOAuthTokenCallback, rememberedCloudUser, takeReturnPath, type CloudUser } from "./lib/cloud";
import { identifyPostHogUser, resetPostHogUser } from "./lib/posthog";
import { getPreviewMode } from "./lib/preview";
import { PreviewAppShell, PreviewAuthShell } from "./components/PreviewShell";

const Onboarding = lazy(() => import("./components/Onboarding").then((m) => ({ default: m.Onboarding })));
const LoginScreen = lazy(() => import("./components/LoginScreen").then((m) => ({ default: m.LoginScreen })));
// Main-window pages load in the background once the app is up, so the first
// click on Finance, Connectors and the rest shows the page, not "Loading…".
const pageLoaders: (() => Promise<unknown>)[] = [];
function page<T extends ComponentType<any>>(load: () => Promise<{ default: T }>) {
  pageLoaders.push(load);
  return lazy(load);
}
function preloadPages() {
  const run = () => pageLoaders.forEach((load) => void load().catch(() => {}));
  const idle = (window as { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number }).requestIdleCallback;
  if (idle) idle(run, { timeout: 3000 });
  else setTimeout(run, 1500);
}
const loadChatView = () => import("./components/ChatView").then((m) => ({ default: m.ChatView }));
const ChatView = page(loadChatView);
const SettingsPage = page(() => import("./components/Settings").then((m) => ({ default: m.SettingsPage })));
const SearchModal = page(() => import("./components/SearchModal").then((m) => ({ default: m.SearchModal })));
const ProjectView = page(() => import("./components/ProjectView").then((m) => ({ default: m.ProjectView })));
const AnalyticsPage = lazy(() => import("./components/AnalyticsPage").then((m) => ({ default: m.AnalyticsPage })));
const PlanPage = page(() => import("./components/PlanPage").then((m) => ({ default: m.PlanPage })));
const ConnectorsPage = page(() => import("./components/ConnectorsPage").then((m) => ({ default: m.ConnectorsPage })));
const SkillsPage = page(() => import("./components/SkillsPage").then((m) => ({ default: m.SkillsPage })));
const AdminPage = lazy(() => import("./components/AdminPage").then((m) => ({ default: m.AdminPage })));
const InboxPage = page(() => import("./components/InboxPage").then((m) => ({ default: m.InboxPage })));
const TodayPage = page(() => import("./components/today/TodayPage").then((m) => ({ default: m.TodayPage })));
const NotesPage = page(() => import("./components/notes/NotesPage").then((m) => ({ default: m.NotesPage })));
const MeetingsPage = page(() => import("./components/meetings/MeetingsPage").then((m) => ({ default: m.MeetingsPage })));
const ScheduledTasksPage = page(() => import("./components/scheduled/ScheduledTasksPage").then((m) => ({ default: m.ScheduledTasksPage })));
const FinancePage = page(() => import("./components/finance/FinancePage").then((m) => ({ default: m.FinancePage })));
const CrewPage = page(() => import("./components/crew/CrewPage").then((m) => ({ default: m.CrewPage })));
const CompanionView = lazy(() => import("./components/companion/CompanionView").then((m) => ({ default: m.CompanionView })));
const PilotBar = lazy(() => import("./components/pilot/PilotBar").then((m) => ({ default: m.PilotBar })));
const PilotPointer = lazy(() => import("./components/pilot/PilotPointer").then((m) => ({ default: m.PilotPointer })));
const ShareWindowApp = lazy(() => import("./components/ShareWindowApp").then((m) => ({ default: m.ShareWindowApp })));
const DesktopBillingReturn = lazy(() => import("./components/DesktopBillingReturn").then((m) => ({ default: m.DesktopBillingReturn })));
import { isDesktopBillingReturn, isPlanPath, opensPlanPage, readBillingReturn, type BillingReturn } from "./lib/billingReturn";
import { KeybindingsModal } from "./components/KeybindingsModal";
import { PermissionPrompt } from "./components/PermissionPrompt";
import { PaymentNotice } from "./components/PaymentNotice";
import { BootProgress } from "./components/BootProgress";
import { ReportProblem } from "./components/ReportProblem";
import { RecordingIndicator } from "./components/meetings/Recording";
import { resumeIfRecording } from "./lib/meetingRecorder";
import { EarlyScreenChrome, WindowControls } from "./components/TitleBar";


function OfflineBanner() {
  const offline = useApp((s) => s.backendOffline);
  const bootstrap = useApp((s) => s.bootstrap);
  const [reconnecting, setReconnecting] = useState(false);
  const [reporting, setReporting] = useState(false);

  // Reconnect on its own once the backend answers again, so nobody has to restart the app.
  useEffect(() => {
    if (!offline) return;
    let busy = false;
    const t = setInterval(async () => {
      if (busy) return;
      busy = true;
      try {
        await api.waitForBackend(2); // 2 tries: the second asks the shell to restart a dead backend
        api.logEvent("back online: backend answered again");
        await bootstrap();
      } catch {}
      busy = false;
    }, 5000);
    return () => clearInterval(t);
  }, [offline, bootstrap]);

  const handleRetry = async () => {
    setReconnecting(true);
    try {
      await bootstrap();
    } catch {}
    setReconnecting(false);
  };

  return (
    <>
      {offline && (
        <div className="shrink-0 border-b border-warning/20 bg-warning/5 px-4 py-2 flex items-center justify-between gap-3 text-[11.5px] text-ink animate-in fade-in duration-200">
          <div className="flex items-center gap-2">
            <span className="font-semibold flex shrink-0 items-center gap-1.5">
              <AlertTriangle className="h-3.5 w-3.5 text-warning" />
              Running Offline:
            </span>
            <span className="text-ink-muted">
              zWork can't reach its engine right now. Trying again every few seconds; your chats are still here.
            </span>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              onClick={() => setReporting(true)}
              className="ring-focus cursor-pointer rounded-lg px-2.5 py-1 text-[11px] font-semibold text-ink transition-colors hover:bg-state-hover"
            >
              Report a problem
            </button>
            <button
              onClick={handleRetry}
              disabled={reconnecting}
              className="px-2.5 py-1 text-[11px] font-semibold bg-warning/10 hover:bg-warning/20 text-ink rounded-lg transition-colors border border-warning/30 disabled:opacity-50 cursor-pointer"
            >
              {reconnecting ? "Connecting..." : "Reconnect"}
            </button>
          </div>
        </div>
      )}
      {/* Outside the banner: it goes away when the engine is back, and what they were writing shouldn't. */}
      {reporting && <ReportProblem where="offline" onClose={() => setReporting(false)} />}
    </>
  );
}

/**
 * Full-screen gate wrapper for the pre-app screens that render as bare
 * divs (blank boot states). Gives them a drag strip + caption buttons on
 * Windows, where the window has no native decorations to fall back on.
 * LoginScreen/Onboarding/BootProgress mount their own EarlyScreenChrome.
 */
function GateScreen({ children }: { children: ReactNode }) {
  return (
    <div className="relative h-screen w-screen overflow-hidden bg-paper">
      <EarlyScreenChrome />
      {children}
    </div>
  );
}

/**
 * Detect whether this webview is the overlay window, synchronously.
 * Tauri injects the window label into `__TAURI_INTERNALS__.metadata` before
 * any app JS runs, so this is safe to call at the top of the component.
 */
function isOverlayWindow(): boolean {
  if (typeof window === "undefined") return false;
  const internals = (window as any).__TAURI_INTERNALS__;
  return internals?.metadata?.currentWindow?.label === "overlay";
}

/**
 * Detect whether this webview is the standalone Share Window picker
 * (label "share"). Same synchronous metadata lookup as isOverlayWindow.
 */
function isShareWindow(): boolean {
  if (typeof window === "undefined") return false;
  const internals = (window as any).__TAURI_INTERNALS__;
  return internals?.metadata?.currentWindow?.label === "share";
}

/**
 * Quick control's two windows: the bar ("pilot") and the click-through ring
 * ("pointer"). Outside the desktop app, a local dev server opens them with
 * ?window=pilot, which is how the e2e tests reach the bar.
 */
function pilotWindowLabel(): "pilot" | "pointer" | null {
  if (typeof window === "undefined") return null;
  const label = (window as any).__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
  const asked = label ?? (IS_WEB ? null : new URLSearchParams(window.location.search).get("window"));
  return asked === "pilot" || asked === "pointer" ? asked : null;
}

export default function App() {
  // Detect the overlay window SYNCHRONOUSLY — this must happen before any
  // hooks are called. The window label is constant for the process lifetime,
  // so returning early here keeps the hook count stable across renders
  // (violating this causes React error #300). Previously this was an async
  // state that flipped false→true mid-lifecycle, skipping later hooks.
  const pilotWindow = pilotWindowLabel();
  if (pilotWindow) {
    return <Suspense fallback={null}>{pilotWindow === "pilot" ? <PilotBar /> : <PilotPointer />}</Suspense>;
  }
  if (isOverlayWindow()) {
    if (!COMPANION_ENABLED) return null;
    return (
      <Suspense fallback={<div className="h-screen w-screen bg-transparent" />}>
        <CompanionView />
      </Suspense>
    );
  }
  // The Share Window picker is its own OS window. It renders ONLY the picker,
  // independent of the overlay's 76px frame, so it gets a proper-sized surface.
  if (isShareWindow()) {
    return (
      <Suspense fallback={<div className="h-screen w-screen bg-paper" />}>
        <ShareWindowApp />
      </Suspense>
    );
  }
  // A desktop user's browser coming back from Stripe. The path is fixed for
  // the page load, so this early return keeps the hook count stable too.
  if (isDesktopBillingReturn()) {
    return (
      <Suspense fallback={<div className="h-screen w-screen bg-paper" />}>
        <DesktopBillingReturn kind={readBillingReturn()!} />
      </Suspense>
    );
  }

  const previewMode = getPreviewMode();
  // Handle OAuth token callback from web sign-in (must run before any auth logic)
  handleOAuthTokenCallback();
  const [appVersion, setAppVersion] = useState(fallbackAppVersion());
  const bootstrap = useApp((s) => s.bootstrap);
  // Check for /admin path in web mode
  const [initialView] = useState(() => {
    if (typeof window !== "undefined" && !(window as any).__TAURI_INTERNALS__) {
      if (window.location.pathname === "/admin") return "admin" as const;
      if (opensPlanPage()) return "plan" as const;
      // Signed in from /plan: Google hands the browser back to the origin.
      if (isPlanPath(takeReturnPath())) return "plan" as const;
    }
    return null;
  });
  // Set when the web app opens on a Stripe return path; the Plan page says
  // how checkout or the portal went.
  const [billingReturn] = useState<BillingReturn | null>(() => readBillingReturn());
  const view = useApp((s) => s.view);
  const settings = useApp((s) => s.settings);
  const active = useApp((s) => s.activeChatId);
  const openLanding = useApp((s) => s.openLanding);
  const toggleSidebar = useApp((s) => s.toggleSidebar);
  const setView = useApp((s) => s.setView);
  const setSearchOpen = useApp((s) => s.setSearchOpen);
  const triggerFocusChatInput = useApp((s) => s.triggerFocusChatInput);
  const onboardingDone = useApp((s) => s.onboardingDone);
  const backendReady = useApp((s) => s.backendReady);
  const keybindingsOpen = useApp((s) => s.keybindingsOpen);
  const setKeybindingsOpen = useApp((s) => s.setKeybindingsOpen);

  // Translucency drives the base layer's fill. The base layer is the full-
  // window drag region that sits behind the floating main pane; when native
  // macOS vibrancy is on it goes fully transparent (vibrancy shows through),
  // otherwise it uses a CSS tint+blur fallback or an opaque sidebar fill.
  const translucency = useTranslucencyPref();
  const translucentOn = translucency === "on";
  const useNativeGlass = translucentOn && nativeVibrancySupported();
  const trafficLights = hasTrafficLights();
  // Windows: no native decorations, so the app draws its caption buttons in
  // the pane's top-right corner (see components/TitleBar.tsx).
  const isWin = usesIntegratedTitleBar();
  const sidebarOpen = useApp((s) => s.sidebarOpen);

  // Skip onboarding in browser preview mode (non-Tauri environment)
  const skipOnboarding = typeof window !== "undefined" && !((window as any).__TAURI_INTERNALS__);
  const [updateCard, setUpdateCard] = useState<UpdateCardState | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress>({ phase: "idle" });
  const [recentUpdateNotice, setRecentUpdateNotice] = useState<{
    version: string;
    releaseUrl: string;
    notes?: string;
  } | null>(null);
  // In browser (non-Tauri) dev mode, skip cloud auth entirely and use a local stub.
  // But production web origins (app.tryzwork.app, tryzwork.app) are NOT dev —
  // there we must run real cloud auth, same as the desktop app.
  const isProductionWeb = (() => {
    if (typeof window === "undefined") return false;
    const origin = window.location.origin;
    return (
      origin === "https://app.tryzwork.app" ||
      origin === "https://tryzwork.app" ||
      origin === "https://www.tryzwork.app"
    );
  })();
  const isBrowserDevMode =
    typeof window !== "undefined" &&
    !((window as any).__TAURI_INTERNALS__) &&
    !previewMode &&
    !isProductionWeb;
  const localStubUser: CloudUser = {
    user_id: "local-dev",
    email: "dev@zwork.local",
    name: "Local Dev",
    tier: "free",
    created_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
  };
  const [cloudUser, setCloudUser] = useState<CloudUser | null>(
    previewMode === "app" || previewMode === "demo" ? {
      user_id: previewMode === "demo" ? "demo-user" : "preview-user",
      email: previewMode === "demo" ? "demo@zwork.local" : "preview@zwork.local",
      name: previewMode === "demo" ? "zWork Demo" : "Preview",
      tier: "free",
      created_at: new Date().toISOString(),
      updated_at: new Date().toISOString(),
    } : isBrowserDevMode ? localStubUser : rememberedCloudUser()
  );
  const [cloudLoading, setCloudLoading] = useState(!cloudUser && !previewMode);
  const showLanding = view === "chat" && active === null;

  const showUser = (user: CloudUser | null) =>
    useApp.setState({
      user: user
        ? {
            id: user.user_id,
            email: user.email,
            name: user.name,
            tier: user.tier,
            coupon_code: user.access_code ?? user.coupon_code ?? null,
            team_accepted: !!user.team_accepted,
          }
        : null,
    });
  const syncStoreUser = (user: CloudUser | null) => {
    showUser(user);
    if (!previewMode) void syncTeamModels(user?.team_models ?? []).catch((e) => console.warn("team models:", e));
  };

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  // A meeting was being recorded when the window reloaded: pick the microphone back up.
  useEffect(() => {
    if (!IS_WEB && !previewMode) void resumeIfRecording();
  }, [previewMode]);

  // Tell the desktop companion when chats here start and finish.
  useEffect(() => (COMPANION_ENABLED && IS_TAURI && !IS_WEB ? startCompanionBridge() : undefined), []);

  // Keep the Inbox badge current and notify when a scheduled task leaves something new.
  useEffect(
    () => (IS_TAURI && !IS_WEB && !previewMode ? watchInbox((n) => useApp.setState({ inboxUnreadCount: n })) : undefined),
    [previewMode],
  );

  // Check the Chrome extension outside Settings too, so Home can say when it's out of date.
  useEffect(() => {
    if (IS_WEB) return;
    const check = () => void useApp.getState().checkBrowserBridge();
    check();
    const id = window.setInterval(check, 30_000);
    window.addEventListener("focus", check);
    return () => {
      window.clearInterval(id);
      window.removeEventListener("focus", check);
    };
  }, []);

  // Re-register the saved overlay shortcut on every main-window launch.
  // Rust can't read webview localStorage, so the Tauri boot path hardcodes the
  // default shortcut — without this, a user's custom binding only gets restored
  // when they happen to open Settings (where GlobalShortcutSection re-applies
  // it). Running this on the main window's boot means the saved shortcut works
  // from the moment the app launches, regardless of which view is shown.
  useEffect(() => {
    if (!COMPANION_ENABLED || !(window as any).__TAURI_INTERNALS__) return;
    const saved = localStorage.getItem("zwork:overlay-shortcut");
    if (!saved) return;
    (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("register_overlay_shortcut", { shortcutStr: saved });
      } catch (e) {
        console.warn("Boot: failed to re-register saved overlay shortcut:", e);
      }
    })();
  }, []);

  // Seed Zustand store with stub user in browser dev mode so components
  // that read `useApp(s => s.me)` work without a real cloud session.
  useEffect(() => {
    if (isBrowserDevMode) {
      syncStoreUser(localStubUser);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isBrowserDevMode]);

  useEffect(() => {
    if (initialView === "admin") {
      useApp.getState().setView("admin");
    }
    if (initialView === "plan") {
      useApp.getState().setView("plan");
      // Drop the return path so a reload doesn't repeat its notice.
      window.history.replaceState({}, "", "/");
    }
  }, [initialView]);

  useEffect(() => {
    let cancelled = false;
    void resolveAppVersion().then((version) => {
      if (!cancelled) setAppVersion(version);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // Restore saved zoom level on boot. Goes through lib/zoom.ts so the native
  // webview setZoom() (Tauri) or CSS transform fallback (browser) is applied
  // consistently — never the desync-prone CSS `zoom` property.
  useEffect(() => {
    void applyZoom(loadZoom());
  }, []);

  useEffect(() => {
    // Browser dev mode: stub already set, skip cloud fetch entirely
    if (previewMode || isBrowserDevMode) return;
    let cancelled = false;
    if (cloudUser) showUser(cloudUser);
    void fetchCloudSession()
      .then((user) => {
        if (!cancelled) {
          setCloudUser(user);
          syncStoreUser(user);
        }
      })
      .catch(() => { /* ignore */ })
      .finally(() => {
        if (!cancelled) setCloudLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [previewMode, isBrowserDevMode]);

  useEffect(() => {
    if (previewMode) return;
    return onCloudAuthChanged(() => {
      void fetchCloudSession().then((user) => {
        setCloudUser(user);
        syncStoreUser(user);
      });
    });
  }, [previewMode]);

  useEffect(() => {
    if (previewMode) return;
    if (!cloudUser) {
      resetPostHogUser();
      return;
    }
    identifyPostHogUser(cloudUser);
  }, [cloudUser, previewMode]);

  useEffect(() => {
    if (previewMode) return;
    const enabled = !!settings?.telemetry_enabled;
    setTelemetryEnabled(enabled);
    if (!enabled) {
      stopTelemetrySession("telemetry_disabled");
      return;
    }
    startTelemetrySession({
      appVersion,
      os: navigator.platform,
      screen: showLanding ? "landing" : view,
    });
    return () => {
      stopTelemetrySession("app_unmounted");
    };
  }, [appVersion, settings?.telemetry_enabled, previewMode]);

  useEffect(() => {
    if (previewMode) return;
    void loadChatView();
  }, []);

  useEffect(() => {
    if (previewMode) return;
    setRecentUpdateNotice(consumeInstalledUpdateNotice(appVersion));
  }, [appVersion, previewMode]);

  useEffect(() => {
    if (previewMode) return;
    recordTelemetry("screen_view", {
      screen: showLanding ? "landing" : view,
      has_chat: !!active,
    });
  }, [showLanding, view, active, previewMode]);

  useEffect(() => {
    if (previewMode) return;
    let cancelled = false;

    async function checkForUpdates() {
      const detected = await detectUpdate(appVersion);
      if (cancelled || !detected) return;
      recordTelemetry("update_available", {
        current_version: detected.currentVersion,
        latest_version: detected.latestVersion,
        source: detected.source,
      });

      const dismissed = window.localStorage.getItem("zwork:dismissed-update");
      if (dismissed === detected.latestVersion) return;
      setUpdateCard(detected);
    }

    void checkForUpdates();
    const interval = window.setInterval(() => {
      void checkForUpdates();
    }, 6 * 60 * 60 * 1000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, [appVersion, previewMode]);

  if (previewMode === "auth") {
    return <PreviewAuthShell />;
  }
  if (previewMode === "app") {
    return <PreviewAppShell />;
  }

  const runUpdate = async () => {
    if (!updateCard) return;
    if (updateProgress.phase !== "idle" && updateProgress.phase !== "error") return;
    recordTelemetry("update_started", {
      current_version: updateCard.currentVersion,
      latest_version: updateCard.latestVersion,
      source: updateCard.source,
    });
    setUpdateProgress({ phase: "checking" });
    try {
      const result = await installUpdate(updateCard, setUpdateProgress);
      if (!result.ok) {
        recordTelemetry("update_failed", {
          current_version: updateCard.currentVersion,
          latest_version: updateCard.latestVersion,
          source: updateCard.source,
          reason: "updater_error",
        });
        if (updateCard.source === "github") {
          setUpdateProgress({ phase: "opening" });
          await openReleaseUrl(updateCard.releaseUrl);
          setUpdateProgress({ phase: "idle" });
        } else {
          setUpdateProgress({ phase: "error", message: result.message });
        }
      } else if (result.ok) {
        recordTelemetry("update_finished", {
          current_version: updateCard.currentVersion,
          latest_version: updateCard.latestVersion,
          source: updateCard.source,
        });
      }
    } catch (error) {
      recordTelemetry("update_failed", {
        current_version: updateCard.currentVersion,
        latest_version: updateCard.latestVersion,
        source: updateCard.source,
        reason: "exception",
      });
      setUpdateProgress({
        phase: "error",
        message: error instanceof Error ? error.message : "Update failed.",
      });
    }
  };

  const dismissUpdate = () => {
    if (updateCard) {
      try {
        window.localStorage.setItem("zwork:dismissed-update", updateCard.latestVersion);
      } catch {
        /* ignore */
      }
    }
    setUpdateCard(null);
    setUpdateProgress({ phase: "idle" });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "n") {
        e.preventDefault();
        // Inside a project's sidebar, a new chat starts in that project.
        const { sidebarProjectId, openProject } = useApp.getState();
        if (sidebarProjectId) openProject(sidebarProjectId);
        else openLanding();
      } else if (mod && e.key === "[" && useApp.getState().sidebarProjectId) {
        e.preventDefault();
        useApp.getState().setSidebarProject(null);
      } else if (mod && e.key === "\\") {
        e.preventDefault();
        toggleSidebar();
      } else if (mod && e.key.toLowerCase() === "s") {
        // Cmd/Ctrl+S toggles the sidebar. preventDefault stops the browser's
        // "Save Page" dialog. Kept alongside Cmd+\ so both bindings work.
        e.preventDefault();
        toggleSidebar();
      } else if (mod && e.key === ",") {
        e.preventDefault();
        setView("settings");
      } else if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearchOpen(true);
      } else if (mod && e.key.toLowerCase() === "l") {
        e.preventDefault();
        triggerFocusChatInput();
      } else if (mod && (e.key === "+" || e.key === "=")) {
        e.preventDefault();
        void zoomIn();
      } else if (mod && e.key === "-") {
        e.preventDefault();
        void zoomOut();
      } else if (mod && e.key === "0") {
        e.preventDefault();
        void zoomReset();
      } else if (mod && e.key === "/") {
        e.preventDefault();
        setKeybindingsOpen(!keybindingsOpen);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openLanding, toggleSidebar, setView, setSearchOpen, triggerFocusChatInput, keybindingsOpen, setKeybindingsOpen]);

  const [showLandingOverlay, setShowLandingOverlay] = useState(showLanding);
  // After a send the start page fades out over the chat. It is leaving from
  // the first frame the chat shows, so from then on it can't take clicks,
  // focus or screen-reader attention away from the chat.
  const landingLeaving = showLandingOverlay && !showLanding;
  const landingOverlayRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (landingOverlayRef.current) landingOverlayRef.current.inert = landingLeaving;
  }, [landingLeaving, showLandingOverlay]);
  useEffect(preloadPages, []);
  // Shown only if a page takes longer than a moment; a quick load is just blank paper.
  const panelFallback = (
    <div className="flex h-full w-full items-center justify-center bg-paper">
      <div className="animate-fade-in rounded-2xl border border-line bg-paper-raised px-4 py-2 text-[12.5px] text-ink-muted [animation-delay:400ms]">
        Loading…
      </div>
    </div>
  );

  useEffect(() => {
    if (showLanding) {
      setShowLandingOverlay(true);
      return;
    }
    if (showLandingOverlay) {
      const t = window.setTimeout(() => setShowLandingOverlay(false), 340);
      return () => window.clearTimeout(t);
    }
  }, [showLanding, showLandingOverlay]);
  if (cloudLoading) {
    return (
      <GateScreen>
        <div className="h-screen w-screen bg-paper" />
      </GateScreen>
    );
  }
  if (!cloudUser && !isBrowserDevMode) {
    return (
      <Suspense fallback={<GateScreen><div className="h-screen w-screen bg-paper" /></GateScreen>}>
        <LoginScreen />
      </Suspense>
    );
  }

  // Show onboarding when we know it's NOT done. `null` = still loading; render
  // nothing then to avoid flash. Skip in browser (non-Tauri) preview.
  if (!skipOnboarding && onboardingDone === false) {
    return (
      <Suspense fallback={<div className="h-screen w-screen bg-paper" />}>
        <Onboarding />
      </Suspense>
    );
  }
  if (!skipOnboarding && onboardingDone === null) {
    return (
      <GateScreen>
        <div className="h-screen w-screen bg-paper" />
      </GateScreen>
    );
  }

  // Gate: don't render the main UI until the local backend is healthy.
  // Without this, providers/settings/connectors all load as empty.
  const isTauri = typeof window !== "undefined" && !!(window as any).__TAURI_INTERNALS__;
  if (isTauri && !backendReady) {
    return (
      <GateScreen>
        <BootProgress />
      </GateScreen>
    );
  }

  return (
    <div className="relative h-screen w-screen overflow-hidden">
      {/*
        BASE LAYER — the translucent foundation. Full-window drag region
        (the 5px seams around the main pane + the sidebar area). Fill:
        transparent for native vibrancy, tint+blur CSS fallback off-mac,
        opaque sidebar fill when translucency is off.
        Requires core:window:allow-start-dragging (see lib/drag.ts).
      */}
      <div
        {...dragRegionAttrs()}
        onMouseDown={onDragMouseDown}
        className={cn(
          "app-base absolute inset-0",
          useNativeGlass
            ? "bg-transparent"
            : translucentOn
              ? "bg-paper-sidebar/85 backdrop-blur-xl"
              : "bg-paper-sidebar",
        )}
      >
        <Sidebar />
      </div>

      {/*
        MAIN PANE — floats above the base layer. Rounded, opaque, one
        continuous surface. Its left edge tracks the sidebar so the 5px
        translucent seam stays constant during collapse/expand. A
        draggable band sits at the top of the pane (below); search and
        sidebar toggle are separate window-level controls so they don't
        slide with the pane.
      */}
      <main
        className={cn(
          "app-pane absolute flex flex-col overflow-hidden rounded-[14px] bg-paper shadow-float",
          "transition-[left] duration-200 ease-out",
          "top-[5px] right-[5px] bottom-[5px]",
          sidebarOpen ? "left-[253px]" : "left-[5px]",
        )}
      >
        {/*
          Drag region — the defined draggable area of the main pane. The
          pane is opaque and covers the base layer's full-window drag
          region, so without this the window couldn't be moved from
          inside the pane. SKIPPED for the active-chat view, whose own
          floating header (see ChatView) is the drag region — so the
          header sits at the true top with no empty band above it.
          macOS indents it from the left so it doesn't sit under the
          traffic lights when the sidebar is collapsed.
          On Windows the caption buttons sit over its right end.
        */}
        {!(view === "chat" && active) && (
          <div
            {...dragRegionAttrs()}
            onMouseDown={onDragMouseDown}
            className={cn(
              "h-[38px] shrink-0",
              trafficLights && !sidebarOpen && "ml-[86px]",
            )}
            aria-hidden="true"
          />
        )}
        <OfflineBanner />
        <PaymentNotice user={cloudUser} onUserChanged={(u) => { setCloudUser(u); syncStoreUser(u); }} />
        <div className="relative flex flex-1 min-h-0 overflow-clip">
          {view === "settings" ? (
            <Suspense fallback={panelFallback}>
              <SettingsPage />
            </Suspense>
          ) : view === "analytics" ? (
            <Suspense fallback={panelFallback}>
              <AnalyticsPage />
            </Suspense>
          ) : view === "plan" ? (
            <Suspense fallback={panelFallback}>
              <PlanPage cloudUser={cloudUser!} onUserChanged={(u) => { setCloudUser(u); syncStoreUser(u); }} billingReturn={billingReturn} />
            </Suspense>
          ) : view === "projects" ? (
            <Suspense fallback={panelFallback}>
              <ProjectView />
            </Suspense>
          ) : view === "connectors" ? (
            <Suspense fallback={panelFallback}>
              <ConnectorsPage />
            </Suspense>
          ) : view === "skills" ? (
            <Suspense fallback={panelFallback}>
              <SkillsPage />
            </Suspense>
          ) : view === "inbox" ? (
            <Suspense fallback={panelFallback}>
              <InboxPage />
            </Suspense>
          ) : view === "today" ? (
            <Suspense fallback={panelFallback}>
              <TodayPage />
            </Suspense>
          ) : view === "notes" ? (
            <Suspense fallback={panelFallback}>
              <NotesPage />
            </Suspense>
          ) : view === "meetings" ? (
            <Suspense fallback={panelFallback}>
              <MeetingsPage />
            </Suspense>
          ) : view === "scheduled" ? (
            <Suspense fallback={panelFallback}>
              <ScheduledTasksPage />
            </Suspense>
          ) : view === "crew" ? (
            <Suspense fallback={panelFallback}>
              <CrewPage />
            </Suspense>
          ) : view === "finance" ? (
            <Suspense fallback={panelFallback}>
              <FinancePage />
            </Suspense>
          ) : view === "admin" ? (
            <Suspense fallback={panelFallback}>
              <AdminPage />
            </Suspense>
          ) : (
            <>
              {!showLanding && (
                <Suspense fallback={null}>
                  <ChatView />
                </Suspense>
              )}
              {showLandingOverlay && (
                <div
                  ref={landingOverlayRef}
                  className={cn(
                    "absolute inset-0 z-10 transition-opacity duration-300 ease-out",
                    landingLeaving ? "pointer-events-none opacity-0" : "opacity-100",
                  )}
                >
                  <Landing
                    particlesExiting={landingLeaving}
                    updateCard={updateCard}
                    updateProgress={updateProgress}
                    onUpdate={updateCard ? runUpdate : undefined}
                    onDismissUpdate={updateCard ? dismissUpdate : undefined}
                  />
                </div>
              )}
            </>
          )}
          {recentUpdateNotice && (
            <div className="pointer-events-none absolute inset-x-0 bottom-5 z-20 flex justify-center px-6">
              <div className="pointer-events-auto flex w-full max-w-[640px] items-center gap-3 rounded-2xl hairline bg-paper-raised px-4 py-3 shadow-lift">
                <CheckCircle2 className="h-4 w-4 shrink-0 text-success" />
                <div className="min-w-0 flex-1 text-[12.5px] text-ink">
                  zWork {recentUpdateNotice.version}.{" "}
                  <button
                    type="button"
                    onClick={() => {
                      void openReleaseUrl(recentUpdateNotice.releaseUrl);
                    }}
                    className="inline-flex items-center gap-1 font-medium text-ink underline underline-offset-2"
                  >
                    View changelog <ExternalLink className="h-3.5 w-3.5" />
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => setRecentUpdateNotice(null)}
                  className="press rounded-full p-1 text-ink-faint hover:bg-paper-sunken hover:text-ink"
                  aria-label="Dismiss update notice"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>
          )}
        </div>
      </main>

      <JoinFromLink />
      <TrayRecorder />

      {/*
        WINDOW-LEVEL CONTROLS — search + sidebar toggle. Pinned to the
        top-left of the WINDOW (not the pane), so they never slide when
        the pane expands/contracts on sidebar toggle. With macOS traffic
        lights they sit just to their right, above the logo. Elsewhere they
        share the logo's row: at the sidebar's right end while it's open,
        in the window's corner (beside the chat title) while it's closed.
      */}
      <div
        data-no-drag
        className={cn(
          "absolute z-50 flex items-center gap-0.5",
          trafficLights
            // The traffic lights don't scale with zoom (their centre is 32pt down, measured),
            // so divide by the zoom to keep these 28px buttons centred on them at any zoom.
            ? "left-[calc(80px/var(--zoom-level,1))] top-[calc(32px/var(--zoom-level,1)_-_14px)]"
            : cn(
                "top-[14px] transition-[left] duration-200 ease-out",
                sidebarOpen ? "left-[182px]" : "left-[12px]",
              ),
        )}
      >
        {!sidebarOpen && <RecordingIndicator compact />}
        <IconButton
          icon={<Search />}
          label="Search"
          shortcut={modShortcut("K")}
          tooltipSide="bottom"
          showTooltip={false}
          onClick={() => setSearchOpen(true)}
          size="sm"
        />
        <IconButton
          icon={<PanelLeft />}
          label={sidebarOpen ? "Collapse sidebar" : "Expand sidebar"}
          shortcut={modShortcut("\\")}
          tooltipSide="bottom"
          showTooltip={false}
          onClick={toggleSidebar}
          size="sm"
        />
      </div>

      {isWin && (
        <div className="absolute right-0 top-0 z-50">
          <WindowControls inset />
        </div>
      )}

      {/*
        Window-level overlays — outside the main pane so they cover the whole
        window (search modal, keybindings, permission prompts).
      */}
      <Suspense fallback={null}>
        <SearchModal />
      </Suspense>
      <KeybindingsModal />
      <PermissionPrompt />
    </div>
  );
}
