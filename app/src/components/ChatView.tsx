import { useCallback, useEffect, useRef, useState } from "react";
import { Pencil, Check, X, UserPlus, AlertCircle, Settings as SettingsIcon, RefreshCcw, Download, ChevronDown, ChevronRight, NotebookPen, History, Gauge } from "lucide-react";
import { GlideGroup } from "./Glide";
import { useApp } from "../lib/store";

/** What "Save as a skill" under a finished task sends (the e2e fake model matches it). */
const SAVE_SKILL_ASK = "Save what you just did as a skill, so you can do it the same way next time.";
const ADD_TO_HOME_ASK = "Add this to my Home as a widget.";
import { api } from "../lib/api";
import { ChatInput } from "./ChatInput";
import { Message } from "./Message";
import { NewestFirst } from "./NewestFirst";
import { ConcurrentWorkBanner } from "./ConcurrentWorkBanner";
import { TodoPanel } from "./TodoPanel";
import { dragRegionAttrs, onDragMouseDown } from "../lib/drag";

/** Chat-wide token/cost totals summed from per-message usage, when any exists. */
function chatUsageSummary(messages: { usage?: { input: number; output: number; totalTokens: number; costUsd?: number } }[]) {
  let has = false;
  const sum = { input: 0, output: 0, costUsd: 0 };
  for (const m of messages) {
    if (!m.usage) continue;
    has = true;
    sum.input += m.usage.input;
    sum.output += m.usage.output;
    sum.costUsd += m.usage.costUsd ?? 0;
  }
  return has ? sum : null;
}

import { hasTrafficLights, usesIntegratedTitleBar } from "../lib/platform";
import { CAPTION_CLEARANCE } from "./TitleBar";
import { downloadChatJson, downloadChatMarkdown } from "../lib/chatExport";
import { cn } from "../lib/cn";
import { GroupThread } from "./crew/GroupThread";
import type { GroupSlot } from "./crew/groupChat";
import { CrewAvatar } from "./crew/CrewAvatar";
import { GroupHeaderStrip } from "./crew/GroupHeaderStrip";
import { GroupMembersSheet } from "./crew/GroupMembersSheet";

/** `embedded`: shown as a side panel (the Finance page), so no window-drag header or sidebar gutters. */
export function ChatView({ embedded = false }: { embedded?: boolean } = {}) {
  const chat = useApp((s) =>
    s.activeChatId ? s.chats[s.activeChatId] : undefined,
  );
  const rename = useApp((s) => s.renameChat);
  const retry = useApp((s) => s.retry);
  const setView = useApp((s) => s.setView);
  const openSettings = useApp((s) => s.openSettings);
  const openProject = useApp((s) => s.openProject);
  const chatProject = useApp((s) => (chat?.projectId ? s.projects.find((p) => p.id === chat.projectId) : undefined));
  const regenerateMessage = useApp((s) => s.regenerateMessage);
  const forkFromMessage = useApp((s) => s.forkFromMessage);
  const flagBadResponse = useApp((s) => s.flagBadResponse);
  // Stable so the memoised Message doesn't re-render on every streamed event.
  const saveAsSkill = useCallback(() => {
    void useApp.getState().send(SAVE_SKILL_ASK);
  }, []);
  const addToHome = useCallback(() => {
    void useApp.getState().send(ADD_TO_HOME_ASK);
  }, []);
  const sidebarOpen = useApp((s) => s.sidebarOpen);
  const resolveGate = useApp((s) => s.resolveGate);
  const planMode = useApp((s) => s.planMode);
  const crew = useApp((s) => s.crew);
  // A group chat: its members who are still in the crew, and how many were removed since.
  const groupIds = chat?.crewIds ?? [];
  const groupMembers = groupIds.flatMap((id) => crew.find((member) => member.id === id) ?? []);
  const shared = useApp((s) => !!(chat && s.rooms[chat.id]));
  const isGroup = groupIds.length > 0 || shared;
  const followGroup = useApp((s) => s.followGroup);
  // A shared chat: other people's messages arrive while it's open.
  useEffect(() => {
    if (shared && chat?.id) followGroup(chat.id);
  }, [shared, chat?.id, followGroup]);
  const crewMember = !isGroup && chat?.crewId ? crew.find((member) => member.id === chat.crewId) : undefined;
  const endRef = useRef<HTMLDivElement>(null);
  // The composer floats over the messages; pad them by its live height so the
  // todo box (and a grown draft) push the chat up instead of covering it.
  const composerRef = useRef<HTMLDivElement>(null);
  const [composerH, setComposerH] = useState(176);
  useEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setComposerH(el.offsetHeight + 8));
    ro.observe(el);
    return () => ro.disconnect();
  }, [!!chat]);

  // Detect the active permission gate — scan the chat's messages for the most
  // recent tool part with a pendingGate. This drives the composer's "permission"
  // mode so the user sees the allow/deny card inline where the chatbox was.
  const activeGate = (() => {
    if (!chat) return null;
    for (let i = chat.messages.length - 1; i >= 0; i--) {
      const msg = chat.messages[i];
      if (msg.role !== "assistant") continue;
      for (let j = msg.parts.length - 1; j >= 0; j--) {
        const part = msg.parts[j];
        if (part.kind === "tool" && part.pendingGate) {
          return { messageId: msg.id, gateId: part.pendingGate.gateId, reason: part.pendingGate.reason };
        }
      }
    }
    return null;
  })();

  // The composer mode: question card takes priority over permission card,
  // both take priority over the default chatbox.
  const composerMode: "default" | "question" | "permission" = chat?.pendingQuestion
    ? "question"
    : activeGate
      ? "permission"
      : "default";

  const groupSheet = useApp((s) => s.groupSheet);
  const openGroupSheet = useApp((s) => s.openGroupSheet);
  // The group panel belongs to one chat; moving to another closes it.
  useEffect(() => {
    const open = useApp.getState().groupSheet;
    if (open && open.chatId !== chat?.id) openGroupSheet(null);
  }, [chat?.id, openGroupSheet]);
  const [editing, setEditing] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [exportOpen, setExportOpen] = useState(false);
  const [branchOpen, setBranchOpen] = useState(false);
  const [branches, setBranches] = useState<
    { id: string; created_at: number; message_count: number; preview: string }[]
  >([]);
  const restoreBranch = useApp((s) => s.restoreBranch);
  const deleteBranch = useApp((s) => s.deleteBranch);
  const openBranchPicker = () => {
    if (!chat) return;
    setBranchOpen((v) => !v);
    if (!branchOpen) {
      api.listBranches(chat.id).then((r) => setBranches(r.branches ?? [])).catch(() => setBranches([]));
    }
  };
  const exportRef = useRef<HTMLDivElement>(null);
  const branchRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!branchOpen) return;
    const close = (e: MouseEvent) => {
      if (!branchRef.current?.contains(e.target as Node)) setBranchOpen(false);
    };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setBranchOpen(false); };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [branchOpen]);

  useEffect(() => {
    if (!exportOpen) return;
    const close = (e: MouseEvent) => {
      if (!exportRef.current?.contains(e.target as Node)) setExportOpen(false);
    };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setExportOpen(false); };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [exportOpen]);

  const exportToMarkdown = () => {
    if (!chat) return;
    downloadChatMarkdown(chat);
  };

  const exportToJSON = () => {
    if (!chat) return;
    downloadChatJson(chat);
  };

  useEffect(() => {
    const el = endRef.current;
    if (!el) return;
    const container = el.parentElement;
    if (!container) return;
    const scrollEl = container.parentElement as HTMLElement | null;
    if (!scrollEl) return;
    const distance = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    if (distance <= 0) return;
    if (distance < 300) {
      scrollEl.scrollBy({ top: distance, behavior: "smooth" });
    } else {
      scrollEl.scrollTo({ top: scrollEl.scrollHeight, behavior: "instant" });
    }
  }, [chat?.messages.length, chat?.working, chat?.status]);


  if (!chat) return null;

  const commitRename = () => {
    const t = titleDraft.trim();
    if (!t) return;
    rename(chat.id, t);
    setEditing(false);
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Enter") commitRename();
    if (e.key === "Escape") setEditing(false);
  };

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col bg-paper relative">
      <div className="flex flex-1 flex-col overflow-hidden relative">
        {/*
          Floating chat header — title + export live on their own layer at the
          true top of the chat (the pane drops its own drag band for the
          active-chat view so this can sit there instead — no empty gap above
          it). THIS LAYER IS THE DRAG REGION: empty header background
          initiates a window drag (pane-side dragging stops here for chats),
          while interactive children (title, export, back) are excluded by
          onDragMouseDown's closest() walk. A paper→transparent gradient lets
          messages scroll under the title gracefully.

          On Windows the app's caption buttons sit over the header's right
          end, so it keeps clear of them (CAPTION_CLEARANCE).
        */}
        {/* Embedded (Finance panel): the panel's own header names the chat; a floating title would sit over the messages. */}
        {!embedded && (<div
          {...(embedded ? {} : dragRegionAttrs())}
          onMouseDown={embedded ? undefined : onDragMouseDown}
          className={cn(
            "absolute inset-x-0 top-0 z-20 flex items-center justify-between py-2.5 bg-gradient-to-b from-paper via-paper/95 to-transparent",
            embedded ? "px-3" :
            usesIntegratedTitleBar() ? CAPTION_CLEARANCE : "pr-5",
            // When the sidebar is collapsed, the main pane slides left and the
            // chat title would slide under the window-level search + sidebar toggle.
            // Reserve a left gutter so the title stays clear. Beside macOS
            // traffic lights the controls sit at 80px; elsewhere at 12px (58px wide).
            embedded
              ? ""
              : sidebarOpen
              ? "pl-5"
              : hasTrafficLights()
                ? "pl-[146px]"
                : "pl-[72px]",
          )}
        >
          <div className="flex min-w-0 items-center gap-2">
            {chat.projectId && chatProject && !embedded && (
              // Breadcrumb: "Taxes 2026 ›" before the title. Opens the project and its sidebar.
              <span className="flex min-w-0 shrink items-center gap-0.5" data-no-drag>
                <button
                  type="button"
                  onClick={() => openProject(chat.projectId!)}
                  className="press max-w-[180px] truncate rounded-md px-1.5 py-1 text-[13px] text-ink-muted hover:bg-state-hover hover:text-ink"
                  title={`Open ${chatProject.name}`}
                >
                  {chatProject.name}
                </button>
                <ChevronRight className="h-3.5 w-3.5 shrink-0 text-ink-faint" aria-hidden />
              </span>
            )}
            {isGroup && !embedded && chat && <GroupHeaderStrip chatId={chat.id} onOpen={() => openGroupSheet({ chatId: chat.id })} />}
            {crewMember && !embedded && (
              <span data-no-drag title={`Crew member: ${crewMember.name}`} className="inline-flex shrink-0">
                <CrewAvatar member={crewMember} size={28} />
              </span>
            )}
            {editing ? (
              <div className="flex items-center gap-1" data-no-drag>
                <input
                  type="text"
                  value={titleDraft}
                  onChange={(e) => setTitleDraft(e.target.value)}
                  onKeyDown={handleKeyDown}
                  className="rounded border border-line bg-paper px-2 py-0.5 text-[13px] text-ink focus:outline-none"
                  autoFocus
                />
                <button
                  type="button"
                  onClick={commitRename}
                  className="rounded p-0.5 text-ink-muted hover:bg-state-hover hover:text-ink"
                >
                  <Check className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => setEditing(false)}
                  className="rounded p-0.5 text-ink-muted hover:bg-state-hover hover:text-ink"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : (
              isGroup && !embedded ? (
                // A group's name, people and crew all live in its group panel.
                <button
                  type="button"
                  data-no-drag
                  onClick={() => openGroupSheet({ chatId: chat.id })}
                  className="press flex min-w-0 items-center rounded-md px-1.5 py-1 hover:bg-state-hover"
                  title={chat.title}
                  aria-label={`Group info: ${chat.title}`}
                >
                  <span className="truncate text-[13px] font-medium text-ink">{chat.title}</span>
                </button>
              ) : (
              <button
                type="button"
                onClick={() => {
                  setTitleDraft(chat.title);
                  setEditing(true);
                }}
                className="press group flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 hover:bg-state-hover"
                title="Rename chat"
              >
                <span className="truncate text-[13px] font-medium text-ink">
                  {chat.title}
                </span>
                <Pencil className="h-3 w-3 opacity-0 text-ink-faint transition-opacity group-hover:opacity-100" />
              </button>
              )
            )}
            {isGroup && !embedded && (
              <button
                type="button"
                data-no-drag
                onClick={() => openGroupSheet({ chatId: chat.id, invite: true })}
                className="press ring-focus inline-flex shrink-0 items-center gap-1 rounded-md border border-line bg-paper px-2 py-1 text-[11px] font-medium text-ink transition-colors duration-[140ms] ease-out hover:bg-state-hover"
              >
                <UserPlus className="h-3 w-3" aria-hidden />
                <span>Invite</span>
              </button>
            )}
          </div>
          {/* The Finance panel has its own header with New chat; cost, versions and export stay in the full view. */}
          {!embedded && (<div className="flex shrink-0 items-center gap-2 whitespace-nowrap" data-no-drag>
            {(() => {
              // Only a cost means anything to a non-developer; token counts
              // stay in the tooltip.
              const u = chatUsageSummary(chat.messages);
              if (!u || u.costUsd <= 0) return null;
              return (
                <span
                  className="text-[11px] text-ink-faint tabular-nums mr-1"
                  title={`${u.input.toLocaleString()} tokens in / ${u.output.toLocaleString()} out`}
                >
                  ${u.costUsd.toFixed(u.costUsd < 1 ? 3 : 2)} used
                </span>
              );
            })()}
            <div ref={branchRef} className="relative">
              <button
                type="button"
                onClick={openBranchPicker}
                className="press inline-flex items-center gap-1 rounded-md border border-line bg-paper px-2 py-1 text-[11px] font-medium text-ink hover:bg-state-hover"
                title="Earlier versions of this chat"
              >
                <History className="h-3 w-3" />
                <span>Versions</span>
              </button>
              {branchOpen && (
                <GlideGroup className="absolute top-[calc(100%+4px)] right-0 z-40 w-[280px] animate-fade-in whitespace-normal rounded-xl border border-line bg-paper-raised p-1 shadow-pop" highlightClassName="rounded">
                  {branches.length === 0 && (
                    <div className="px-2.5 py-2 text-[12px] leading-relaxed text-ink-muted">
                      Nothing here yet. When you edit a message you already sent, the replies that came after it are kept here so you can bring them back.
                    </div>
                  )}
                  {branches.map((b) => (
                    <div key={b.id} data-glide="" className="flex items-center gap-1 rounded px-2.5 py-1.5">
                      <button
                        type="button"
                        onClick={async () => {
                          setBranchOpen(false);
                          await restoreBranch(b.id);
                        }}
                        className="min-w-0 flex-1 text-left"
                        title="Bring this version back"
                      >
                        <div className="truncate text-[12px] font-medium text-ink">
                          {b.message_count} message{b.message_count === 1 ? "" : "s"} — {b.preview || "(empty)"}
                        </div>
                        <div className="text-[10px] text-ink-faint">{new Date(b.created_at).toLocaleString()}</div>
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setBranches((prev) => prev.filter((x) => x.id !== b.id));
                          deleteBranch(b.id);
                        }}
                        className="press rounded p-1 text-ink-faint hover:text-error"
                        title="Delete this version"
                      >
                        <X className="h-3 w-3" />
                      </button>
                    </div>
                  ))}
                </GlideGroup>
              )}
            </div>
            <div ref={exportRef} className="relative">
              <button
                type="button"
                onClick={() => setExportOpen((v) => !v)}
                className="press inline-flex items-center gap-1 rounded-md border border-line bg-paper px-2 py-1 text-[11px] font-medium text-ink hover:bg-state-hover"
                title="Export chat history"
              >
                <Download className="h-3 w-3" />
                <span>Export</span>
                <ChevronDown className="h-3 w-3 text-ink-muted" />
              </button>
              {exportOpen && (
                <GlideGroup className="absolute top-[calc(100%+4px)] right-0 z-40 w-[170px] animate-fade-in rounded-xl border border-line bg-paper-raised p-1 shadow-pop" highlightClassName="rounded">
                  <button
                    type="button"
                    onClick={() => {
                      exportToMarkdown();
                      setExportOpen(false);
                    }}
                    data-glide="" className="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-[12px] text-ink font-medium"
                  >
                    Export as Markdown (.md)
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      exportToJSON();
                      setExportOpen(false);
                    }}
                    data-glide="" className="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-[12px] text-ink font-medium"
                  >
                    Export as JSON (.json)
                  </button>
                </GlideGroup>
              )}
            </div>
          </div>)}
        </div>)}

        {/* Messages */}
        <div className="flex-1 overflow-y-auto" style={{ paddingBottom: composerH }}>
          <div className={cn("mx-auto flex max-w-[748px] flex-col gap-5 pb-8", embedded ? "px-4 pt-4" : "px-6 pt-14")}>
            {/* Plan mode indicator — shows when plan mode is active so the user
                knows the agent is restricted to read-only tools. */}
            {planMode && (
              <div className="flex items-center gap-2 rounded-xl border border-accent/20 bg-accent/5 px-3 py-2 text-[12px] text-ink-muted">
                <NotebookPen className="h-3.5 w-3.5 shrink-0 text-accent" />
                <span>Plan first is on — zWork will look into it and suggest a plan without changing anything. Switch it in the menu below the message box.</span>
              </div>
            )}
            <ConcurrentWorkBanner />
            {isGroup && chat.messages.length === 0 && (
              <div data-testid="group-empty" className="mx-auto mt-10 flex max-w-[360px] flex-col items-center text-center">
                <div className="flex -space-x-3">
                  {groupMembers.map((member) => (
                    <span key={member.id} className="rounded-full ring-4 ring-paper"><CrewAvatar member={member} size={56} /></span>
                  ))}
                </div>
                <h2 className="mt-4 text-[15px] font-semibold text-ink">
                  {groupMembers.length ? `Say hi to ${groupMembers.map((m) => m.name).join(", ")}` : shared ? "You're in the group" : "Everyone here has left your crew"}
                </h2>
                <p className="mt-1 text-[13px] text-ink-muted text-balance">
                  {groupMembers.length
                    ? "One of them answers each message. Put @ and a name first to pick who."
                    : shared
                      ? "Messages from everyone in the group show up here."
                      : "Start a new group chat from the Crew page."}
                </p>
              </div>
            )}
            {(() => {
              const renderMessage = (m: (typeof chat.messages)[number], idx: number, group?: GroupSlot) => {
                const isLast = idx === chat.messages.length - 1;
                // A group reply is followed by polling, not a stream: it is live while its member is replying.
                const isStreaming = isLast && (!!chat.working || (!!group && m.role === "assistant" && !!m.speaker && !!chat.replying?.includes(m.speaker)));
                const activities = isStreaming && m.role === "assistant"
                  ? chat.activities
                  : m.activities;
                return (
                  <Message
                    key={m.id}
                    message={m}
                    streaming={isStreaming}
                    activities={activities}
                    status={isStreaming ? chat.status : undefined}
                    group={group}
                    // While a group is busy, an answer asked for again would land after the queued ones,
                    // away from its question, so Regenerate waits until the group is done.
                    onRetry={chat.crewIds?.length && chat.groupBusy ? undefined : regenerateMessage}
                    onBadResponse={flagBadResponse}
                    onFork={forkFromMessage}
                    // A finished task (it used tools) can be saved as a skill. Not
                    // while planning: nothing is written then.
                    // The reply to that ask is the saving itself, so it gets no button.
                    onSaveSkill={
                      isLast && !chat.working && !planMode && m.role === "assistant" && m.activities?.length &&
                      chat.messages[idx - 1]?.content !== SAVE_SKILL_ASK
                        ? saveAsSkill
                        : undefined
                    }
                    // Any finished answer can become a Home widget; the reply to that ask is the widget itself.
                    onAddToHome={
                      isLast && !chat.working && !planMode && m.role === "assistant" && !!m.content.trim() &&
                      chat.messages[idx - 1]?.content !== ADD_TO_HOME_ASK
                        ? addToHome
                        : undefined
                    }
                  />
                );
              };
              return isGroup ? (
                <GroupThread key={chat.id} chat={chat} members={groupMembers} renderMessage={renderMessage} />
              ) : (
                <NewestFirst key={chat.id} count={chat.messages.length}>
                  {(idx) => renderMessage(chat.messages[idx], idx)}
                </NewestFirst>
              );
            })()}
            {chat.error && (
              <div className="flex animate-fade-in items-start gap-2 rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-[12.5px] text-red-700 dark:border-red-900/50 dark:bg-red-950/30 dark:text-red-300">
                <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
                <span className="break-words">{chat.error}</span>
              </div>
            )}
            {chat.limitReached && (
              <div
                role="status"
                data-testid="spend-limit-card"
                className="flex animate-fade-in flex-wrap items-center gap-x-3 gap-y-2 rounded-xl border border-line bg-paper-raised px-3.5 py-3"
              >
                <Gauge className="h-4 w-4 shrink-0 text-ink-muted" aria-hidden />
                <p className="min-w-0 flex-1 text-[13px] leading-5 text-ink">{chat.limitReached}</p>
                <button
                  type="button"
                  onClick={() => openSettings("usage")}
                  className="press inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line px-2.5 py-1 text-[12.5px] font-medium text-ink hover:bg-state-hover"
                >
                  Open Usage
                </button>
              </div>
            )}
            {chat.needsSetup && !chat.working && (
              <div className="flex animate-fade-in items-center gap-2 rounded-lg border border-line bg-paper-sunken px-3 py-2">
                <button
                  type="button"
                  onClick={() => setView("settings")}
                  className="press inline-flex items-center gap-1.5 rounded-md border border-line px-2.5 py-1 text-[12.5px] font-medium text-ink hover:bg-state-hover"
                >
                  <SettingsIcon className="h-3.5 w-3.5" /> Open Settings
                </button>
                <button
                  type="button"
                  onClick={() => void retry()}
                  className="press inline-flex items-center gap-1.5 rounded-md border border-line bg-paper-sunken px-2.5 py-1 text-[12.5px] font-medium text-ink hover:bg-paper hover:border-line-strong"
                >
                  <RefreshCcw className="h-3.5 w-3.5" /> Retry
                </button>
              </div>
            )}
            <div ref={endRef} />
          </div>
        </div>

        {/* Composer — floating directly over the chat text. When the agent asks
            a question or needs permission, the composer morphs into an inline
            card (question/permission mode) instead of showing the textarea. */}
        <div ref={composerRef} className={cn("absolute bottom-0 left-0 right-0 bg-gradient-to-t from-paper via-paper/95 to-transparent pb-5 pt-10 pointer-events-none z-10", embedded ? "px-3" : "px-6")}>
          <div className="mx-auto max-w-[700px] pointer-events-auto">
            <TodoPanel />
            <ChatInput
              autoFocus
              placeholder={isGroup ? "Message the group, or @name someone" : "Reply to zWork"}
              compact={embedded}
              mode={composerMode}
              question={chat.pendingQuestion ? { question: chat.pendingQuestion.question, options: chat.pendingQuestion.options } : undefined}
              permission={activeGate ? { reason: activeGate.reason } : undefined}
              onAnswerQuestion={(answer) => void useApp.getState().answerQuestion(chat.id, answer)}
              onResolvePermission={(allow, otherText) => {
                if (activeGate) {
                  void resolveGate(chat.id, activeGate.messageId, activeGate.gateId, allow);
                  // Deny-with-instruction: deliver the typed text to the agent
                  // as the next user message so it isn't silently dropped.
                  if (!allow && otherText?.trim()) {
                    void useApp.getState().send(otherText.trim());
                  }
                }
              }}
            />
          </div>
        </div>
      </div>
      {/* A new group with only people isn't shared until its first link, so Invite opens the panel either way. */}
      {groupSheet && chat && (isGroup || groupSheet.invite) && groupSheet.chatId === chat.id && (
        <GroupMembersSheet key={chat.id} chatId={chat.id} startInvite={!!groupSheet.invite} onClose={() => openGroupSheet(null)} />
      )}
    </div>
  );
}
