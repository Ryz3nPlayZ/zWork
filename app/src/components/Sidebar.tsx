import {
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  SquarePen,
  Settings,
  Trash2,
  MoreHorizontal,
  ChevronDown,
  FolderOpen,
  BarChart3,
  CreditCard,
  Plug,
  BookOpen,
  Inbox,
  Clock,
  Bot,
  ChartLine,
  Sun,
  Mail,
  NotebookPen,
} from "lucide-react";
import { cn } from "../lib/cn";
import { GlideGroup } from "./Glide";
import { hasTrafficLights, modShortcut } from "../lib/platform";
import { IS_WEB } from "../lib/api";
import { nativeVibrancySupported, useTranslucencyPref } from "../lib/translucency";
import { Logo } from "./Logo";
import { IconButton } from "./IconButton";
import { CrewAvatar } from "./crew/CrewAvatar";
import { useApp, bucketFor, type ChatBucket, type View } from "../lib/store";

export function Sidebar() {
  // The web app is chat only; everything else lives in the desktop app.
  const demo = IS_WEB;
  const translucency = useTranslucencyPref();
  const translucentOn = translucency === "on";
  // Native macOS vibrancy shows real desktop behind a fully transparent aside;
  // everywhere else, use a translucent tint + blur as a CSS-only fallback.
  const useNativeGlass = translucentOn && nativeVibrancySupported();
  const open = useApp((s) => s.sidebarOpen);
  const summaries = useApp((s) => s.chatSummaries);
  const crew = useApp((s) => s.crew);
  const crewById = useMemo(() => new Map(crew.map((m) => [m.id, m])), [crew]);
  const active = useApp((s) => s.activeChatId);
  const openChat = useApp((s) => s.openChat);
  const deleteChat = useApp((s) => s.deleteChat);
  const openLanding = useApp((s) => s.openLanding);
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const setActiveProject = useApp((s) => s.setActiveProject);
  const inboxUnread = useApp((s) => s.inboxUnreadCount);
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);

  // Exclude chats that belong to any project from the sidebar
  const projectChatIds = useMemo(() => {
    const ids = new Set<string>();
    for (const s of summaries) {
      if (s.project_id) ids.add(s.id);
    }
    return ids;
  }, [summaries]);

  const sidebarSummaries = useMemo(() => summaries.filter((c) => !projectChatIds.has(c.id)), [summaries, projectChatIds]);

  const grouped = useMemo(() => {
    const buckets: Record<ChatBucket, typeof sidebarSummaries> = {
      Today: [],
      "This week": [],
      Earlier: [],
    };
    for (const c of sidebarSummaries) {
      buckets[bucketFor(c.updated_at)].push(c);
    }
    return buckets;
  }, [sidebarSummaries]);

  return (
    // Collapse is now purely visual: the outer <aside> animates its width from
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
      {/* Fixed-width inner wrapper: holds the actual sidebar content at its
          natural 248px while the outer aside collapses. Prevents reflow. */}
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

        {/* Primary actions */}
        <GlideGroup role="navigation" className="flex flex-col gap-0.5 px-2 pt-4 pb-2" highlightClassName="rounded-md">
          <SidebarButton
            icon={<SquarePen />}
            label="New chat"
            shortcut={modShortcut("N")}
            onClick={() => openLanding()}
            active={view === "chat" && active === null}
          />
          {/* Desktop-only views — hidden on the web. */}
          {!demo && (
            <SidebarButton
              icon={<Sun />}
              label="Today"
              onClick={() => setView("today")}
              active={view === "today"}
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
              icon={<Inbox />}
              label="Inbox"
              badge={inboxUnread}
              onClick={() => setView("inbox")}
              active={view === "inbox"}
            />
          )}
          {!demo && (
            <SidebarButton
              icon={<Mail />}
              label="Mail"
              onClick={() => setView("mail")}
              active={view === "mail"}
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
              icon={<Bot />}
              label="Crew"
              onClick={() => setView("crew")}
              active={view === "crew"}
            />
          )}
          {!demo && (
            <SidebarButton
              icon={<ChartLine />}
              label="Finance"
              onClick={() => setView("finance")}
              active={view === "finance"}
            />
          )}
          {/* Tasks (kanban) — deferred for reimplementation. The current
              TasksPage (Board/List/Calendar) is fully built and its store
              actions + backend (taskstore.rs) work, but the UX is being
              redesigned. The route still resolves if `setView("tasks")` is
              called directly. See docs/tasks-backlog.md for the plan. */}
          {!demo && (
            <SidebarButton
              icon={<FolderOpen />}
              label="Projects"
              onClick={() => {
                setActiveProject(null);
                setView("projects");
              }}
              active={view === "projects"}
            />
          )}
          {!demo && (
            <SidebarButton
              icon={<Plug />}
              label="Connectors"
              onClick={() => setView("connectors")}
              active={view === "connectors"}
            />
          )}
          {!demo && (
            <SidebarButton
              icon={<BookOpen />}
              label="Skills"
              onClick={() => setView("skills")}
              active={view === "skills"}
            />
          )}
        </GlideGroup>

        {/* Chat history */}
        <div className="scrollbar-none mt-3 flex-1 overflow-x-hidden overflow-y-auto pb-3">
          {/* One highlight for the whole history, so it slides across buckets like the nav above. */}
          <GlideGroup className="px-2" highlightClassName="rounded-md">
            {(["Today", "This week", "Earlier"] as ChatBucket[]).map((bucket) => {
              const items = grouped[bucket];
              if (items.length === 0) return null;
              return (
                <div key={bucket} className="mt-3 first:mt-1">
                  <SectionLabel title={bucket} />
                  <ul className="mt-1 flex flex-col">
                    {items.map((c) => {
                      const isActive = view === "chat" && c.id === active;
                      const rowMenuOpen = openMenuId === c.id;
                      return (
                        <li
                          key={c.id}
                          className={cn(
                            "group/item relative",
                            rowMenuOpen ? "z-50" : "z-0 hover:z-20 focus-within:z-20",
                          )}
                        >
                          <button
                            type="button"
                            data-glide=""
                            onClick={() => {
                              setOpenMenuId(null);
                              void openChat(c.id);
                            }}
                            className={cn(
                              "press flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12.5px] text-ink-muted",
                              "hover:text-ink group-hover/item:text-ink",
                              isActive &&
                              "bg-state-selected hover:bg-state-selected font-semibold text-ink",
                            )}
                          >
                            {crewById.get(c.crew_id ?? "") && (
                              <CrewAvatar member={crewById.get(c.crew_id!)!} size={18} className="shrink-0" />
                            )}
                            <span className="truncate pr-6">{c.title}</span>
                          </button>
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
                              onOpenChange={(next) => {
                                setOpenMenuId((current) => {
                                  if (next) return c.id;
                                  return current === c.id ? null : current;
                                });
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
                </div>
              );
            })}
            {sidebarSummaries.length === 0 && (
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

        {/* Footer */}
        <div className="border-t border-edge-muted px-2 py-3">
          <div className="flex flex-col gap-0.5">
            {demo ? (
              // The web app is where accounts are managed, so plan and usage
              // sit in the open rather than under More.
              <>
                <SidebarButton
                  icon={<CreditCard />}
                  label="Plan & billing"
                  active={view === "plan"}
                  onClick={() => setView("plan")}
                />
                <SidebarButton
                  icon={<BarChart3 />}
                  label="Usage"
                  active={view === "analytics"}
                  onClick={() => setView("analytics")}
                />
              </>
            ) : (
              <MoreMenuButton view={view} setView={setView} />
            )}
            <SidebarButton
              icon={<Settings />}
              label="Settings"
              shortcut={modShortcut(",")}
              active={view === "settings"}
              onClick={() => setView("settings")}
            />
          </div>
        </div>
      </div>
    </aside>
  );
}

/**
 * "More" — a persistent toggle above Settings that expands Analytics / Plan
 * upward, inline within the sidebar footer. Previously this floated out to the right
 * (clipped by overflow-x-hidden) and auto-collapsed on selection. Now it stays
 * open after picking an item so the user doesn't have to re-expand it every
 * time — the chevron indicates state, and clicking the toggle row collapses it.
 */
function MoreMenuButton({
  view,
  setView,
}: {
  view: View;
  setView: (view: View) => void;
}) {
  const [open, setOpen] = useState(false);

  const items: { id: View; label: string; icon: React.ReactNode }[] = [
    { id: "analytics", label: "Analytics", icon: <BarChart3 className="h-4 w-4" /> },
    { id: "plan", label: "Plan", icon: <CreditCard className="h-4 w-4" /> },
  ];

  return (
    <div className="relative">
      {open && (
        <div className="mb-0.5 flex flex-col gap-0.5 pl-2" role="group" aria-label="More navigation">
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => {
                // Intentionally do NOT collapse — keep the panel open so the
                // user can switch between these views without re-expanding.
                setView(item.id);
              }}
              className={cn(
                "press flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12.5px]",
                view === item.id
                  ? "bg-state-selected font-semibold text-ink"
                  : "text-ink-muted hover:bg-state-hover hover:text-ink",
              )}
            >
              {item.icon}
              {item.label}
            </button>
          ))}
        </div>
      )}
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className={cn(
          "press group flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-[13px] text-ink-muted",
          "hover:bg-state-hover hover:text-ink",
          open && "text-ink",
        )}
      >
        <span className="flex h-5 w-5 items-center justify-center text-ink-muted group-hover:text-ink">
          <MoreHorizontal className="h-4 w-4" />
        </span>
        <span className="flex-1 text-left">More</span>
        <ChevronDown
          className={cn(
            "h-3.5 w-3.5 text-ink-faint transition-transform duration-150",
            !open && "rotate-180",
          )}
        />
      </button>
    </div>
  );
}

function SectionLabel({ title }: { title: string }) {
  return (
    <div className="flex items-center justify-between px-2">
      <span className="text-[11.5px] font-medium text-ink-faint">
        {title}
      </span>
    </div>
  );
}

function SidebarButton({
  icon,
  label,
  shortcut,
  badge,
  active,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  shortcut?: string;
  badge?: number;
  active?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      data-glide=""
      type="button"
      onClick={onClick}
      className={cn(
        "press group flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-[13px] text-ink-muted",
        "hover:text-ink",
        active && "bg-state-selected hover:bg-state-selected font-semibold text-ink",
      )}
    >
      <span className="flex h-5 w-5 items-center justify-center text-ink-muted group-hover:text-ink [&_svg]:h-[16px] [&_svg]:w-[16px]">
        {icon}
      </span>
      <span className="flex-1 text-left">{label}</span>
      {badge && badge > 0 ? (
        <span className="min-w-[18px] rounded-full bg-accent/15 px-1.5 text-center text-[10px] font-semibold leading-[18px] text-accent">
          {badge > 99 ? "99+" : badge}
        </span>
      ) : shortcut ? (
        <span className="font-mono text-[10.5px] text-ink-faint">{shortcut}</span>
      ) : null}
    </button>
  );
}

function RowMenu({
  open,
  onOpenChange,
  onDelete,
}: {
  open: boolean;
  onOpenChange: (next: boolean) => void;
  onDelete: () => void;
}) {
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;

    const onDocMouseDown = (e: MouseEvent) => {
      const root = rootRef.current;
      if (!root) return;
      if (!root.contains(e.target as Node)) {
        onOpenChange(false);
      }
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

  return (
    <div
      ref={rootRef}
      className="relative"
      onClick={(e) => e.stopPropagation()}
    >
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
        <div
          className="absolute right-0 top-full z-[300] mt-1 w-[150px] animate-fade-in rounded-xl border border-line bg-paper-raised p-1 shadow-pop"
          role="menu"
          aria-label="Chat actions"
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            onClick={() => {
              onDelete();
              onOpenChange(false);
            }}
            role="menuitem"
            className="press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-error hover:bg-error/10"
          >
            <Trash2 className="h-3.5 w-3.5" /> Delete chat
          </button>
        </div>
      )}
    </div>
  );
}
