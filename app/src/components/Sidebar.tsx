import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  animate,
  motion,
  useMotionValue,
  useReducedMotion,
  type AnimationPlaybackControls,
} from "framer-motion";
import {
  SquarePen,
  Settings,
  Trash2,
  MoreHorizontal,
  Folder,
  FolderOpen,
  FolderInput,
  FolderMinus,
  BarChart3,
  CreditCard,
  Inbox,
  Clock,
  Bot,
  ChartLine,
  House,
  NotebookPen,
  ChevronLeft,
  ChevronRight,
  Plus,
  FileText,
  Keyboard,
  LifeBuoy,
  LogOut,
  AudioLines,
  Sparkles,
} from "lucide-react";
import { cn } from "../lib/cn";
import { GlideGroup } from "./Glide";
import { hasTrafficLights, modShortcut } from "../lib/platform";
import { api, IS_WEB, type ApiChatSummary, type CrewMember, type Project } from "../lib/api";
import { fetchAnalyticsSummary, getCloudToken } from "../lib/cloud";
import { nativeVibrancySupported, useTranslucencyPref } from "../lib/translucency";
import { Logo } from "./Logo";
import { IconButton } from "./IconButton";
import { CrewAvatar } from "./crew/CrewAvatar";
import { memberInk, plainPreview, ROOM_PREFIX, roomMember } from "./crew/groupChat";
import { useResolvedTheme } from "../lib/theme";
import { friendlyPath } from "./ProjectView";
import { useApp, bucketFor, type ChatBucket } from "../lib/store";
import { RecordingIndicator } from "./meetings/Recording";

/** Width of one pane. The sidebar is a window onto a two-pane track: home, then a project. */
const PANE = 248;
/** Projects listed on the home pane before "All projects". */
const HOME_PROJECTS = 5;

export function Sidebar() {
  const translucency = useTranslucencyPref();
  const translucentOn = translucency === "on";
  // Native macOS vibrancy shows real desktop behind a fully transparent aside;
  // everywhere else, use a translucent tint + blur as a CSS-only fallback.
  const useNativeGlass = translucentOn && nativeVibrancySupported();
  const open = useApp((s) => s.sidebarOpen);
  const openLanding = useApp((s) => s.openLanding);

  return (
    // Collapse is purely visual: the outer <aside> animates its width from
    // 248px → 0 and clips. Content always renders in a fixed-width inner div so
    // nothing reflows during the animation. The toggle lives in App.tsx's
    // floating controls, not here. No border-r — the 5px gap to the floating
    // main pane (and its rounded edge + shadow) provide the visual separation.
    <aside
      className={cn(
        "relative h-full shrink-0 overflow-hidden",
        // Translucency: native macOS vibrancy → fully transparent so the
        // desktop shows through. CSS fallback (Win/Linux/web) → translucent
        // tint + blur over the page. Off → the standard opaque sidebar fill.
        useNativeGlass
          ? "bg-transparent native-glass"
          : translucentOn
            ? "bg-paper-sidebar/85 backdrop-blur-xl"
            : "bg-paper-sidebar",
        "transition-[width] duration-200 ease-out",
        open ? "w-[248px]" : "w-0",
      )}
    >
      <div className="flex h-full w-[248px] flex-col">
        {/*
          Logo header — brand row only. Search + sidebar toggle are
          window-level controls (see App.tsx) pinned at the top-left so
          they don't slide with the pane. With macOS traffic lights this
          row is pushed below them and the control row so the logo clears
          both; elsewhere the logo takes the top row and the controls sit at
          its right end.
        */}
        <div
          className={cn(
            "flex shrink-0 items-center px-2 pb-1",
            hasTrafficLights() ? "pt-[56px]" : "pt-2",
          )}
        >
          <button
            type="button"
            onClick={() => openLanding()}
            data-no-drag
            className="logo-hover-trigger press group flex items-center gap-2.5 rounded-lg p-1.5 pl-2"
            aria-label="Home"
            title="Home (new chat)"
          >
            <span className="logo-spin-target inline-flex">
              <Logo size={28} />
            </span>
            <span className="text-[14px] font-semibold tracking-tight text-ink">
              <span className="lowercase">z</span>
              <span>Work</span>
            </span>
          </button>
        </div>

        <PaneTrack />

        <div className="border-t border-edge-muted px-2 py-2">
          <AccountRow />
        </div>
      </div>
    </aside>
  );
}

// ---- The sliding track ----

/** Apple's scroll-deceleration projection: where a flick of `v` px/s comes to rest. */
function project(v: number, rate = 0.998) {
  return ((v / 1000) * rate) / (1 - rate);
}

/** Past an end the pane follows less and less, so it reads as "nothing more here", not frozen. */
function rubberband(overshoot: number) {
  const c = 0.55;
  return (overshoot * PANE * c) / (PANE + c * Math.abs(overshoot));
}

/**
 * Home and the open project sit side by side on one 496px track. Clicking a
 * project (or its tag on a chat) slides left into it; "All chats", ⌘[ or a
 * two-finger swipe right slides back. The slide is a spring that starts from
 * wherever the track is, so it can be swiped or clicked mid-flight.
 */
function PaneTrack() {
  const sidebarProjectId = useApp((s) => s.sidebarProjectId);
  const setSidebarProject = useApp((s) => s.setSidebarProject);
  const projects = useApp((s) => s.projects);
  const reduceMotion = useReducedMotion();

  // The right pane keeps showing the last project while sliding home, and a
  // swipe left from home can bring it back.
  const [shownProjectId, setShownProjectId] = useState<string | null>(sidebarProjectId);
  useEffect(() => {
    if (sidebarProjectId) setShownProjectId(sidebarProjectId);
  }, [sidebarProjectId]);
  const shownProject = projects.find((p) => p.id === shownProjectId);
  useEffect(() => {
    // The project was deleted: nothing left to slide to.
    if (shownProjectId && projects.length > 0 && !shownProject && !sidebarProjectId) setShownProjectId(null);
  }, [shownProjectId, shownProject, projects.length, sidebarProjectId]);

  // The sidebar always shows the chat you have open: opening one from outside
  // this project (Search, Inbox, "Recent elsewhere") slides back home.
  const activeChatProject = useApp((s) => {
    if (s.view !== "chat" || !s.activeChatId) return undefined;
    const chat = s.chats[s.activeChatId];
    if (chat) return chat.projectId ?? null;
    const summary = s.chatSummaries.find((c) => c.id === s.activeChatId);
    return summary ? summary.project_id || null : undefined;
  });
  useEffect(() => {
    if (sidebarProjectId && activeChatProject !== undefined && activeChatProject !== sidebarProjectId) {
      setSidebarProject(null);
    }
  }, [sidebarProjectId, activeChatProject, setSidebarProject]);

  const inProject = !!sidebarProjectId;
  const x = useMotionValue(inProject ? -PANE : 0);
  const opacity = useMotionValue(1);
  const anim = useRef<AnimationPlaybackControls | null>(null);
  const releaseVelocity = useRef(0);
  const viewportRef = useRef<HTMLDivElement>(null);
  const homeRef = useRef<HTMLDivElement>(null);
  const projectRef = useRef<HTMLDivElement>(null);
  const [announce, setAnnounce] = useState("");

  const settle = useCallback(
    (toProject: boolean) => {
      const target = toProject ? -PANE : 0;
      anim.current?.stop();
      if (reduceMotion) {
        // No slide: swap in place with a short crossfade.
        x.set(target);
        opacity.set(0);
        anim.current = animate(opacity, 1, { duration: 0.15, ease: "easeOut" });
        return;
      }
      const velocity = releaseVelocity.current;
      releaseVelocity.current = 0;
      anim.current = animate(x, target, { type: "spring", visualDuration: 0.35, bounce: 0, velocity });
    },
    [reduceMotion, x, opacity],
  );

  // Every change of pane, however it was asked for, lands here.
  const firstRun = useRef(true);
  useEffect(() => {
    if (firstRun.current) {
      firstRun.current = false;
      return;
    }
    settle(inProject);
    setAnnounce(inProject ? `Showing ${shownProject?.name ?? "project"}` : "Showing all chats");
    // If focus was in the pane that is going away, hand it to the first row of the new one.
    const leaving = inProject ? homeRef.current : projectRef.current;
    const arriving = inProject ? projectRef.current : homeRef.current;
    if (leaving && document.activeElement && leaving.contains(document.activeElement)) {
      requestAnimationFrame(() => arriving?.querySelector<HTMLElement>("button")?.focus({ preventScroll: true }));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inProject]);

  // Two-finger horizontal swipe. Tracks the fingers 1:1 once the motion is
  // clearly sideways, then on release throws to whichever pane the momentum
  // points at. Vertical scrolling of the lists is left alone.
  const canReachProject = !!shownProject;
  const canReachRef = useRef(canReachProject);
  canReachRef.current = canReachProject;
  const inProjectRef = useRef(inProject);
  inProjectRef.current = inProject;
  const shownIdRef = useRef(shownProjectId);
  shownIdRef.current = shownProjectId;

  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const g = {
      active: false,
      axis: null as null | "x" | "y",
      ax: 0,
      ay: 0,
      base: 0,
      samples: [] as { t: number; x: number }[],
      timer: 0 as number | ReturnType<typeof setTimeout>,
      tail: false,
      lastT: 0,
    };

    const release = () => {
      const wasX = g.axis === "x";
      g.active = false;
      g.axis = null;
      g.tail = wasX;
      if (!wasX) return;
      const maxLeft = canReachRef.current ? -PANE : 0;
      let toProject: boolean;
      if (reduceMotion) {
        toProject = g.ax > 30 ? canReachRef.current : g.ax < -30 ? false : inProjectRef.current;
      } else {
        const s = g.samples;
        let v = 0;
        if (s.length >= 2) {
          const a = s[0];
          const b = s[s.length - 1];
          const dt = Math.max(1, b.t - a.t);
          v = ((b.x - a.x) / dt) * 1000;
        }
        releaseVelocity.current = v;
        const resting = x.get() + project(v);
        toProject = maxLeft < 0 && resting < -PANE / 2;
      }
      if (toProject === inProjectRef.current) {
        settle(toProject);
      } else {
        setSidebarProject(toProject ? shownIdRef.current : null);
      }
    };

    const onWheel = (e: WheelEvent) => {
      const now = performance.now();
      const sideways = Math.abs(e.deltaX) > Math.abs(e.deltaY);
      // The trackpad keeps sending momentum events after the fingers lift; ignore that tail.
      if (!g.active && g.tail && now - g.lastT < 150) {
        g.lastT = now;
        if (sideways) e.preventDefault();
        return;
      }
      g.tail = false;
      if (!g.active) {
        if (!sideways || Math.abs(e.deltaX) < 0.5) return;
        g.active = true;
        g.axis = null;
        g.ax = 0;
        g.ay = 0;
        g.samples = [];
      }
      g.lastT = now;
      clearTimeout(g.timer);
      g.timer = setTimeout(release, 110);

      if (g.axis === null) {
        g.ax += e.deltaX;
        g.ay += e.deltaY;
        if (Math.abs(g.ay) > 10 && Math.abs(g.ay) >= Math.abs(g.ax)) {
          g.axis = "y";
          return;
        }
        if (Math.abs(g.ax) <= 10) {
          if (sideways) e.preventDefault();
          return;
        }
        g.axis = "x";
        anim.current?.stop();
        g.base = x.get();
        g.ax = 0;
      }
      if (g.axis !== "x") return;
      e.preventDefault();
      g.ax += e.deltaX;
      if (reduceMotion) return;
      const min = canReachRef.current ? -PANE : 0;
      let raw = g.base - g.ax;
      if (raw > 0) raw = rubberband(raw);
      else if (raw < min) raw = min - rubberband(min - raw);
      x.set(raw);
      g.samples.push({ t: now, x: raw });
      while (g.samples.length > 2 && now - g.samples[0].t > 100) g.samples.shift();
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
      clearTimeout(g.timer);
    };
  }, [reduceMotion, settle, setSidebarProject, x]);

  return (
    <div
      ref={viewportRef}
      className="relative min-h-0 flex-1 overflow-hidden"
      // Focus moving into a menu can scroll a clipped box sideways; the track does the moving here.
      onScroll={(e) => {
        if (e.currentTarget.scrollLeft) e.currentTarget.scrollLeft = 0;
      }}
    >
      <motion.div className="flex h-full w-[496px]" style={{ x, opacity }}>
        <div
          ref={homeRef}
          className="flex h-full w-[248px] shrink-0 flex-col"
          aria-hidden={inProject || undefined}
          {...inertProps(inProject)}
        >
          <HomePane />
        </div>
        <div
          ref={projectRef}
          className="flex h-full w-[248px] shrink-0 flex-col"
          aria-hidden={!inProject || undefined}
          {...inertProps(!inProject)}
        >
          {shownProject && <ProjectPane project={shownProject} />}
        </div>
      </motion.div>
      <div className="sr-only" aria-live="polite">
        {announce}
      </div>
    </div>
  );
}

/** React 18 has no typed `inert`; an empty string turns it on. */
function inertProps(on: boolean): Record<string, string> {
  return on ? { inert: "" } : {};
}

// ---- Home pane ----

export function useFinanceShown() {
  const pref = useApp((s) => s.showFinance);
  const view = useApp((s) => s.view);
  const hasFinanceChats = useApp((s) => s.chatSummaries.some((c) => c.crew_id === "finance"));
  // Never chosen: keep it for people who already use it. Always shown while you're on it.
  return view === "finance" || (pref ?? hasFinanceChats);
}

/** Last activity in a project: its own edits or any of its chats. */
function useProjectsByRecent() {
  const projects = useApp((s) => s.projects);
  const summaries = useApp((s) => s.chatSummaries);
  return useMemo(() => {
    const latest = new Map<string, number>();
    for (const c of summaries) {
      if (!c.project_id) continue;
      latest.set(c.project_id, Math.max(latest.get(c.project_id) ?? 0, c.updated_at));
    }
    const at = (p: Project) => Math.max(p.updated_at, latest.get(p.id) ?? 0);
    return [...projects].sort((a, b) => Number(!!b.starred) - Number(!!a.starred) || at(b) - at(a));
  }, [projects, summaries]);
}

function HomePane() {
  // The web app is chat only; everything else lives in the desktop app.
  const demo = IS_WEB;
  const summaries = useApp((s) => s.chatSummaries);
  const active = useApp((s) => s.activeChatId);
  const openLanding = useApp((s) => s.openLanding);
  const view = useApp((s) => s.view);
  const sidebarOpen = useApp((s) => s.sidebarOpen);
  const setView = useApp((s) => s.setView);
  const setActiveProject = useApp((s) => s.setActiveProject);
  const activeProjectId = useApp((s) => s.activeProjectId);
  const openProject = useApp((s) => s.openProject);
  const setNewProjectOpen = useApp((s) => s.setNewProjectOpen);
  const inboxUnread = useApp((s) => s.inboxUnreadCount);
  const chatsLoaded = useApp((s) => s.chatsLoaded);
  const showFinance = useFinanceShown();
  const projects = useProjectsByRecent();

  const grouped = useMemo(() => {
    const buckets: Record<ChatBucket, ApiChatSummary[]> = {
      Today: [],
      "This week": [],
      Earlier: [],
    };
    for (const c of summaries) buckets[bucketFor(c.updated_at)].push(c);
    return buckets;
  }, [summaries]);

  return (
    <>
      <GlideGroup role="navigation" aria-label="Main" className="flex flex-col gap-0.5 px-2 pt-4 pb-2" highlightClassName="rounded-md">
        <SidebarButton
          icon={<SquarePen />}
          label="New chat"
          shortcut={modShortcut("N")}
          onClick={() => openLanding()}
          active={view === "chat" && active === null}
        />
        {!demo && (
          <SidebarButton
            icon={<House />}
            label="Home"
            onClick={() => setView("today")}
            active={view === "today"}
          />
        )}
        {!demo && (
          <SidebarButton
            icon={<Inbox />}
            label="Inbox"
            badge={inboxUnread}
            onClick={() => setView("inbox")}
            active={view === "inbox"}
          />
        )}
        {!demo && (
          <SidebarButton
            icon={<NotebookPen />}
            label="Notes"
            onClick={() => setView("notes")}
            active={view === "notes"}
          />
        )}
        {!demo && (
          <SidebarButton
            icon={<AudioLines />}
            label="Meetings"
            onClick={() => setView("meetings")}
            active={view === "meetings"}
          />
        )}
        {!demo && (
          <SidebarButton
            icon={<Clock />}
            label="Scheduled"
            onClick={() => setView("scheduled")}
            active={view === "scheduled"}
          />
        )}
        {!demo && (
          <SidebarButton
            icon={<Bot />}
            label="Crew"
            onClick={() => setView("crew")}
            active={view === "crew"}
          />
        )}
        {!demo && showFinance && (
          <SidebarButton
            icon={<ChartLine />}
            label="Finance"
            onClick={() => setView("finance")}
            active={view === "finance"}
          />
        )}
      </GlideGroup>
      {!demo && sidebarOpen && (
        <div className="px-2 pt-1.5 empty:hidden">
          <RecordingIndicator />
        </div>
      )}

      <div className="scrollbar-none mt-2 flex-1 overflow-x-hidden overflow-y-auto pb-3">
        {!demo && (
          <GlideGroup className="px-2" highlightClassName="rounded-md">
            <SectionLabel
              title="Projects"
              action={
                <IconButton
                  icon={<Plus />}
                  label="New project"
                  size="sm"
                  onClick={() => {
                    setActiveProject(null);
                    setView("projects");
                    setNewProjectOpen(true);
                  }}
                />
              }
            />
            <ul className="mt-0.5 flex flex-col">
              {projects.slice(0, HOME_PROJECTS).map((p) => (
                <li key={p.id}>
                  <SidebarButton
                    icon={<Folder />}
                    label={p.name}
                    small
                    trailing={<ChevronRight className="h-3.5 w-3.5 text-ink-faint" aria-hidden />}
                    onClick={() => openProject(p.id)}
                    active={view === "projects" && activeProjectId === p.id}
                  />
                </li>
              ))}
              <li>
                <SidebarButton
                  icon={<FolderOpen />}
                  label={projects.length === 0 ? "Start a project" : "All projects"}
                  small
                  onClick={() => {
                    setActiveProject(null);
                    setView("projects");
                  }}
                  active={view === "projects" && !activeProjectId}
                />
              </li>
            </ul>
          </GlideGroup>
        )}

        <GlideGroup className="mt-2 px-2" highlightClassName="rounded-md">
          {(["Today", "This week", "Earlier"] as ChatBucket[]).map((bucket) => {
            const items = grouped[bucket];
            if (items.length === 0) return null;
            return (
              <div key={bucket} className="mt-3 first:mt-1">
                <SectionLabel title={bucket} />
                <ChatList chats={items} showProjectTag />
              </div>
            );
          })}
          {chatsLoaded && summaries.length === 0 && (
            <div className="mt-6 px-2 text-[12px] text-ink-faint">
              No chats yet. Press{" "}
              <kbd className="rounded border border-line bg-paper-raised px-1 py-[1px] font-mono text-[10.5px] text-ink-muted">
                {modShortcut("N")}
              </kbd>{" "}
              to start.
            </div>
          )}
        </GlideGroup>
      </div>
    </>
  );
}

// ---- Project pane ----

function ProjectPane({ project }: { project: Project }) {
  const summaries = useApp((s) => s.chatSummaries);
  const view = useApp((s) => s.view);
  const activeProjectId = useApp((s) => s.activeProjectId);
  const setSidebarProject = useApp((s) => s.setSidebarProject);
  const openProject = useApp((s) => s.openProject);
  const [fileCount, setFileCount] = useState<number | null>(null);

  useEffect(() => {
    let live = true;
    setFileCount(null);
    api
      .getProjectFiles(project.id)
      .then((r) => live && setFileCount(r.files.length))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [project.id, project.updated_at, project.folder]);

  const own = useMemo(
    () => summaries.filter((c) => c.project_id === project.id).sort((a, b) => b.updated_at - a.updated_at),
    [summaries, project.id],
  );
  const elsewhere = useMemo(
    () =>
      summaries
        .filter((c) => c.project_id !== project.id)
        .sort((a, b) => b.updated_at - a.updated_at)
        .slice(0, 3),
    [summaries, project.id],
  );
  const onPage = view === "projects" && activeProjectId === project.id;

  return (
    <>
      <GlideGroup role="navigation" aria-label={project.name} className="flex flex-col gap-0.5 px-2 pt-4 pb-2" highlightClassName="rounded-md">
        <SidebarButton
          icon={<ChevronLeft />}
          label="All chats"
          shortcut={modShortcut("[")}
          onClick={() => setSidebarProject(null)}
        />
      </GlideGroup>

      <div className="px-4 pt-2">
        <div className="flex items-center gap-2">
          <FolderOpen className="h-4 w-4 shrink-0 text-ink-muted" aria-hidden />
          <span className="truncate text-[13.5px] font-semibold text-ink" title={project.name}>
            {project.name}
          </span>
        </div>
        {project.folder && (
          <button
            type="button"
            onClick={() => void api.openFile(project.folder!, true).catch(() => {})}
            className={cn(
              "press mt-0.5 block max-w-full truncate pl-6 text-left text-[11.5px] hover:text-ink",
              project.folder_missing ? "text-error" : "text-ink-faint",
            )}
            title={project.folder_missing ? "zWork can't find this folder" : `Show ${project.folder}`}
          >
            {project.folder_missing ? "Folder can't be found" : friendlyPath(project.folder)}
          </button>
        )}
      </div>

      <GlideGroup className="flex flex-col gap-0.5 px-2 pt-3 pb-2" highlightClassName="rounded-md">
        <SidebarButton
          icon={<SquarePen />}
          label="New chat here"
          onClick={() => openProject(project.id)}
          active={onPage}
        />
        <SidebarButton
          icon={<FileText />}
          label="Instructions"
          onClick={() => {
            openProject(project.id);
            useApp.setState({ projectInstructionsRequest: project.id });
          }}
        />
        {project.folder && !project.folder_missing && (
          <SidebarButton
            icon={<Folder />}
            label="Open folder"
            count={fileCount ?? undefined}
            onClick={() => void api.openFile(project.folder!, true).catch(() => {})}
          />
        )}
      </GlideGroup>

      <div className="scrollbar-none mt-1 flex-1 overflow-x-hidden overflow-y-auto pb-3">
        <GlideGroup className="px-2" highlightClassName="rounded-md">
          <div className="mt-1">
            <SectionLabel title="Chats" />
            {own.length > 0 ? (
              <ChatList chats={own} />
            ) : (
              <p className="mt-1 px-2 text-[12px] text-ink-faint">No chats in this project yet.</p>
            )}
          </div>
          {elsewhere.length > 0 && (
            <div className="mt-4">
              <SectionLabel title="Recent elsewhere" />
              <ChatList chats={elsewhere} showProjectTag />
            </div>
          )}
        </GlideGroup>
      </div>
    </>
  );
}

// ---- Chat rows ----

/** Hides the part of a 20px avatar that the next one (8px overlap) covers, plus a 2px gap. */
const STACK_CUT = "radial-gradient(circle at 22px 50%, transparent 11.5px, #000 12px)";

/** A group chat's row: the members' stacked avatars, the title and "Max: the latest words". */
function GroupRowLabel({ chat, crewById }: { chat: ApiChatSummary; crewById: Map<string, CrewMember> }) {
  const theme = useResolvedTheme();
  const room = useApp((s) => s.rooms[chat.id]);
  // The other people first, then the crew, like the chat's header.
  const people = (room?.room?.members ?? []).filter((p) => p.user_id !== room?.me).map((p) => roomMember(ROOM_PREFIX + p.name));
  const members = [...people, ...(chat.crew_ids ?? []).flatMap((id) => crewById.get(id) ?? [])];
  const shown = members.slice(0, 3);
  const last = chat.last_speaker ?? "";
  const speaker = last.startsWith(ROOM_PREFIX) ? roomMember(last) : last ? crewById.get(last) : undefined;
  const text = plainPreview(chat.last_preview || chat.preview || "");
  const who = chat.last_speaker === "" ? "You" : speaker?.name.split(/\s+/)[0];
  const sidebar = useMemo(() => getComputedStyle(document.documentElement).getPropertyValue("--paper-sidebar").trim(), [theme]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <>
      <span className="flex shrink-0 -space-x-2" aria-hidden="true">
        {shown.map((m, i) => (
          // A cut-out where the next avatar overlaps, not a ring: the sidebar can be see-through,
          // and a ring in its colour shows as a pale disc on top of the wallpaper.
          <span key={m.id} className="flex rounded-full" style={i < shown.length - 1 ? { WebkitMaskImage: STACK_CUT, maskImage: STACK_CUT } : undefined}>
            <CrewAvatar member={m} size={20} />
          </span>
        ))}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate">{chat.title}</span>
        {text && (
          <span data-testid="group-row-preview" className="block truncate text-[11.5px] font-normal text-ink-muted">
            {who && <span className="font-medium" style={{ color: speaker ? memberInk(speaker.color, sidebar) : undefined }}>{who}: </span>}
            {text}
          </span>
        )}
      </span>
    </>
  );
}

function ChatList({ chats, showProjectTag = false }: { chats: ApiChatSummary[]; showProjectTag?: boolean }) {
  const crew = useApp((s) => s.crew);
  const crewById = useMemo(() => new Map(crew.map((m) => [m.id, m])), [crew]);
  const rooms = useApp((s) => s.rooms);
  const projects = useApp((s) => s.projects);
  const projectById = useMemo(() => new Map(projects.map((p) => [p.id, p])), [projects]);
  const active = useApp((s) => s.activeChatId);
  const view = useApp((s) => s.view);
  const openChat = useApp((s) => s.openChat);
  const deleteChat = useApp((s) => s.deleteChat);
  const moveChatToProject = useApp((s) => s.moveChatToProject);
  const setSidebarProject = useApp((s) => s.setSidebarProject);
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);

  return (
    <ul className="mt-1 flex flex-col">
      {chats.map((c) => {
        const isActive = view === "chat" && c.id === active;
        const rowMenuOpen = openMenuId === c.id;
        const member = crewById.get(c.crew_id ?? "");
        const proj = c.project_id ? projectById.get(c.project_id) : undefined;
        return (
          <li
            key={c.id}
            data-glide=""
            className={cn(
              "group/item relative flex items-center rounded-md pr-7",
              rowMenuOpen ? "z-50" : "z-0 hover:z-20 focus-within:z-20",
              isActive && "bg-state-selected",
            )}
          >
            <button
              type="button"
              onClick={() => {
                setOpenMenuId(null);
                void openChat(c.id);
              }}
              aria-current={isActive ? "page" : undefined}
              className={cn(
                "press flex min-w-0 flex-1 items-center gap-2 rounded-md py-1.5 pl-2 text-left text-[12.5px] text-ink-muted",
                "hover:text-ink group-hover/item:text-ink",
                isActive && "font-semibold text-ink",
              )}
            >
              {c.crew_ids?.length || rooms[c.id] ? (
                <GroupRowLabel chat={c} crewById={crewById} />
              ) : (
                <>
                  {member && <CrewAvatar member={member} size={18} className="shrink-0" />}
                  <span className="truncate">{c.title}</span>
                </>
              )}
            </button>
            {showProjectTag && proj && (
              <button
                type="button"
                onClick={() => setSidebarProject(proj.id)}
                className="press ml-1 max-w-[76px] shrink-0 truncate rounded-md border border-line px-1.5 text-[10.5px] leading-[17px] text-ink-faint hover:text-ink"
                title={`Show ${proj.name}`}
              >
                {proj.name}
              </button>
            )}
            <div
              className={cn(
                "absolute right-1 top-1/2 -translate-y-1/2 transition-opacity",
                rowMenuOpen
                  ? "pointer-events-auto opacity-100"
                  : "pointer-events-none opacity-0 group-hover/item:pointer-events-auto group-hover/item:opacity-100 group-focus-within/item:pointer-events-auto group-focus-within/item:opacity-100",
              )}
            >
              <RowMenu
                open={rowMenuOpen}
                projectName={proj?.name}
                projects={projects.filter((p) => p.id !== c.project_id)}
                onOpenChange={(next) => {
                  setOpenMenuId((current) => {
                    if (next) return c.id;
                    return current === c.id ? null : current;
                  });
                }}
                onMove={(projectId) => {
                  setOpenMenuId(null);
                  void moveChatToProject(c.id, projectId).catch((e) => console.warn("move chat failed:", e));
                }}
                onDelete={() => {
                  setOpenMenuId(null);
                  void deleteChat(c.id);
                }}
              />
            </div>
          </li>
        );
      })}
    </ul>
  );
}

function RowMenu({
  open,
  projectName,
  projects,
  onOpenChange,
  onMove,
  onDelete,
}: {
  open: boolean;
  /** The project the chat is in, if any. */
  projectName?: string;
  /** Projects it can move to. */
  projects: Project[];
  onOpenChange: (next: boolean) => void;
  onMove: (projectId: string | null) => void;
  onDelete: () => void;
}) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    if (!open) {
      setPicking(false);
      return;
    }
    const onDocMouseDown = (e: MouseEvent) => {
      const root = rootRef.current;
      if (root && !root.contains(e.target as Node)) onOpenChange(false);
    };
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") onOpenChange(false);
    };
    document.addEventListener("mousedown", onDocMouseDown);
    document.addEventListener("keydown", onEsc);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      document.removeEventListener("keydown", onEsc);
    };
  }, [open, onOpenChange]);

  const item =
    "press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-ink focus-visible:outline-none";

  return (
    <div ref={rootRef} className="relative" onClick={(e) => e.stopPropagation()}>
      <IconButton
        icon={<MoreHorizontal />}
        label="More actions"
        size="sm"
        showTooltip={false}
        onClick={(e) => {
          e.stopPropagation();
          onOpenChange(!open);
        }}
        aria-haspopup="menu"
        aria-expanded={open}
      />
      {open && (
        <GlideGroup
          className="absolute right-0 top-full z-[300] mt-1 w-[200px] animate-fade-in rounded-xl border border-line bg-paper-raised p-1 shadow-pop"
          highlightClassName="rounded-lg"
          role="menu"
          aria-label="Chat actions"
          onClick={(e) => e.stopPropagation()}
        >
          {!IS_WEB && (
            <>
              {picking ? (
                <div className="max-h-[220px] overflow-y-auto">
                  <div className="px-2.5 pb-1 pt-1.5 text-[11.5px] font-medium text-ink-faint">Move to</div>
                  {projects.length === 0 && (
                    <div className="px-2.5 py-2 text-[12px] text-ink-faint">No other projects yet.</div>
                  )}
                  {projects.map((p) => (
                    <button key={p.id} type="button" role="menuitem" data-glide="" className={item} onClick={() => onMove(p.id)}>
                      <Folder className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
                      <span className="truncate">{p.name}</span>
                    </button>
                  ))}
                </div>
              ) : (
                <button type="button" role="menuitem" data-glide="" className={item} onClick={() => setPicking(true)}>
                  <FolderInput className="h-3.5 w-3.5 text-ink-muted" />
                  <span className="flex-1">Move to project…</span>
                  <ChevronRight className="h-3.5 w-3.5 text-ink-faint" />
                </button>
              )}
              {projectName && !picking && (
                <button type="button" role="menuitem" data-glide="" className={item} onClick={() => onMove(null)}>
                  <FolderMinus className="h-3.5 w-3.5 text-ink-muted" />
                  <span className="truncate">Remove from {projectName}</span>
                </button>
              )}
              {!picking && <div className="my-1 h-px bg-line" role="separator" />}
            </>
          )}
          {!picking && (
            <button
              type="button"
              onClick={() => {
                onDelete();
                onOpenChange(false);
              }}
              role="menuitem"
              data-glide=""
              className="press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-error focus-visible:outline-none"
            >
              <Trash2 className="h-3.5 w-3.5" /> Delete chat
            </button>
          )}
        </GlideGroup>
      )}
    </div>
  );
}

// ---- Account row ----

function initials(name: string) {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "?";
  return (parts[0][0] + (parts.length > 1 ? parts[parts.length - 1][0] : "")).toUpperCase();
}

/** How much of the allowance is left right now (the tighter of the 5-hour and weekly windows). */
function useAllowanceLeft(signedIn: boolean) {
  const [left, setLeft] = useState<number | null>(null);
  const lastFetch = useRef(0);
  useEffect(() => {
    if (!signedIn || !getCloudToken()) {
      setLeft(null);
      return;
    }
    let live = true;
    const load = () => {
      const now = Date.now();
      if (now - lastFetch.current < 60_000) return;
      lastFetch.current = now;
      fetchAnalyticsSummary()
        .then((s) => {
          if (!live) return;
          const week = s.weekly_used / Math.max(1, s.weekly_limit);
          const hours = s.five_hour_used / Math.max(1, s.five_hour_limit);
          setLeft(Math.max(0, Math.round((1 - Math.max(week, hours)) * 100)));
        })
        .catch(() => {});
    };
    load();
    window.addEventListener("focus", load);
    return () => {
      live = false;
      window.removeEventListener("focus", load);
    };
  }, [signedIn]);
  return left;
}

function AccountRow() {
  const user = useApp((s) => s.user);
  const me = useApp((s) => s.me);
  const profileName = useApp((s) => s.settings?.profile?.name?.trim());
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const openSettings = useApp((s) => s.openSettings);
  const setKeybindingsOpen = useApp((s) => s.setKeybindingsOpen);
  const signOut = useApp((s) => s.signOut);
  const name = profileName || user?.name || me?.name || "You";
  const left = useAllowanceLeft(!!user);
  const paid = user?.tier === "pro" || user?.tier === "max";
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onEsc);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onEsc);
    };
  }, [open]);

  const go = (fn: () => void) => () => {
    setOpen(false);
    fn();
  };
  const item =
    "press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-ink focus-visible:outline-none";

  return (
    <div ref={rootRef} className="relative">
      {open && (
        <GlideGroup
          className="absolute bottom-full left-0 right-0 z-[300] mb-1 animate-fade-in rounded-xl border border-line bg-paper-raised p-1 shadow-pop"
          highlightClassName="rounded-lg"
          role="menu"
          aria-label="Account"
        >
          <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => openSettings())}>
            <Settings className="h-3.5 w-3.5 text-ink-muted" />
            <span className="flex-1">Settings</span>
            <span className="font-mono text-[10.5px] text-ink-faint">{modShortcut(",")}</span>
          </button>
          {/* Upgrading is one click from the account menu, not three. */}
          <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => setView("plan"))}>
            {paid ? <CreditCard className="h-3.5 w-3.5 text-ink-muted" /> : <Sparkles className="h-3.5 w-3.5 text-accent" />}
            {paid ? "Plan & billing" : "Upgrade plan"}
          </button>
          {IS_WEB ? (
            <>
              <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => setView("analytics"))}>
                <BarChart3 className="h-3.5 w-3.5 text-ink-muted" />
                Usage
              </button>
            </>
          ) : (
            <>
              <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => openSettings("usage"))}>
                <BarChart3 className="h-3.5 w-3.5 text-ink-muted" />
                Usage
              </button>
              <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => setKeybindingsOpen(true))}>
                <Keyboard className="h-3.5 w-3.5 text-ink-muted" />
                <span className="flex-1">Keyboard shortcuts</span>
                <span className="font-mono text-[10.5px] text-ink-faint">{modShortcut("/")}</span>
              </button>
              <button type="button" role="menuitem" data-glide="" className={item} onClick={go(() => openSettings("help"))}>
                <LifeBuoy className="h-3.5 w-3.5 text-ink-muted" />
                Help & about
              </button>
            </>
          )}
          {user && (
            <>
              <div className="my-1 h-px bg-line" role="separator" />
              <button type="button" role="menuitem" data-glide="" className={item} onClick={go(signOut)}>
                <LogOut className="h-3.5 w-3.5 text-ink-muted" />
                Sign out
              </button>
            </>
          )}
        </GlideGroup>
      )}
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-haspopup="menu"
        aria-expanded={open}
        className={cn(
          "press flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left text-[13px] text-ink-muted hover:bg-state-hover hover:text-ink",
          (open || view === "settings") && "text-ink",
        )}
        title={`${name} — settings and account`}
      >
        {user?.picture ? (
          <img src={user.picture} alt="" className="h-6 w-6 shrink-0 rounded-full object-cover" />
        ) : (
          <span
            aria-hidden
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-state-selected text-[10px] font-semibold text-ink"
          >
            {initials(name)}
          </span>
        )}
        <span className="min-w-0 flex-1 truncate font-medium text-ink">{name}</span>
        {left !== null && (
          <span className={cn("shrink-0 text-[11px]", left <= 20 ? "text-accent" : "text-ink-muted")}>{left}% left</span>
        )}
      </button>
    </div>
  );
}

// ---- Shared bits ----

function SectionLabel({ title, action }: { title: string; action?: React.ReactNode }) {
  return (
    <div className="flex h-6 items-center justify-between px-2">
      <span className="text-[11.5px] font-medium text-ink-muted">{title}</span>
      {action}
    </div>
  );
}

function SidebarButton({
  icon,
  label,
  shortcut,
  badge,
  count,
  trailing,
  small = false,
  active,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  shortcut?: string;
  badge?: number;
  /** A quiet number on the right, like how many files are in a folder. */
  count?: number;
  trailing?: React.ReactNode;
  /** List rows (projects) use the chat rows' size, not the nav's. */
  small?: boolean;
  active?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      data-glide=""
      type="button"
      onClick={onClick}
      aria-current={active ? "page" : undefined}
      className={cn(
        "press group flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-ink-muted",
        small ? "text-[12.5px]" : "text-[13px]",
        "hover:text-ink",
        active && "bg-state-selected hover:bg-state-selected font-semibold text-ink",
      )}
    >
      <span className="flex h-5 w-5 shrink-0 items-center justify-center text-ink-muted group-hover:text-ink [&_svg]:h-[16px] [&_svg]:w-[16px]">
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate text-left">{label}</span>
      {badge && badge > 0 ? (
        <span className="min-w-[18px] rounded-full bg-accent/15 px-1.5 text-center text-[10px] font-semibold leading-[18px] text-accent">
          {badge > 99 ? "99+" : badge}
        </span>
      ) : shortcut ? (
        <span className="font-mono text-[10.5px] text-ink-faint">{shortcut}</span>
      ) : count !== undefined ? (
        <span className="text-[11px] text-ink-faint">{count}</span>
      ) : (
        trailing ?? null
      )}
    </button>
  );
}
