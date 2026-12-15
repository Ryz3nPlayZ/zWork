import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, ArrowRight, CalendarClock, Check, CheckCheck, FileText, RotateCw, Trash2, X } from "lucide-react";
import { useApp } from "../lib/store";
import { api, type CrewMember } from "../lib/api";
import { asksOk, collapseRepeats, isLong, isToday, normalizeBody, okNote, shortTime, stepOf, type InboxEntry } from "../lib/inbox";
import { AssistantMarkdown } from "./Message";
import { CrewAvatar } from "./crew/CrewAvatar";
import { Logo } from "./Logo";
import { Button, EmptyState, ListGroup, PageShell, RowIconButton, SectionHeading, useConfirm } from "./page/Page";

/** How long a dismissed message can be brought back before it is deleted. */
const UNDO_MS = 5000;
/** Messages drawn at first; older ones wait behind "Show older messages". */
const PAGE = 40;

export function InboxPage() {
  const inboxItems = useApp((s) => s.inboxItems);
  const scheduledTasks = useApp((s) => s.scheduledTasks);
  const crew = useApp((s) => s.crew);
  const chatSummaries = useApp((s) => s.chatSummaries);
  const fetchInbox = useApp((s) => s.fetchInbox);
  const fetchSchedules = useApp((s) => s.fetchSchedules);
  const markRead = useApp((s) => s.markInboxRead);
  const markAllRead = useApp((s) => s.markAllInboxRead);
  const deleteItems = useApp((s) => s.deleteInboxItems);
  const runScheduleNow = useApp((s) => s.runScheduleNow);
  const openChat = useApp((s) => s.openChat);
  const setView = useApp((s) => s.setView);

  const [dismissed, setDismissed] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<string | null>(null);
  const [rerun, setRerun] = useState<Set<string>>(new Set());
  const [rowError, setRowError] = useState<{ id: string; message: string } | null>(null);
  const [shown, setShown] = useState(PAGE);
  const [confirmNode, ask] = useConfirm();
  const timers = useRef(new Map<string, { handle: number; ids: string[] }>());

  useEffect(() => {
    void fetchInbox();
    // Task names say where each message came from.
    void fetchSchedules();
    // Pick up messages that background runs post while the page is open.
    const id = setInterval(() => void fetchInbox(), 30_000);
    return () => clearInterval(id);
  }, [fetchInbox, fetchSchedules]);

  // Leaving the page commits any pending dismissals.
  useEffect(() => {
    const t = timers.current;
    return () => {
      for (const { handle, ids } of t.values()) {
        window.clearTimeout(handle);
        void deleteItems(ids);
      }
    };
  }, [deleteItems]);

  const entries = useMemo(() => collapseRepeats(inboxItems), [inboxItems]);
  const taskById = useMemo(() => new Map(scheduledTasks.map((t) => [t.id, t])), [scheduledTasks]);
  const chatCrew = useMemo(() => new Map(chatSummaries.map((c) => [c.id, c.crew_id])), [chatSummaries]);

  function read(entry: InboxEntry) {
    for (const id of entry.unreadIds) void markRead(id);
  }

  function dismiss(entry: InboxEntry) {
    const key = entry.item.id;
    setDismissed((d) => new Set(d).add(key));
    timers.current.set(key, {
      ids: entry.ids,
      handle: window.setTimeout(() => {
        timers.current.delete(key);
        void deleteItems(entry.ids);
      }, UNDO_MS),
    });
  }

  function undo(key: string) {
    window.clearTimeout(timers.current.get(key)?.handle);
    timers.current.delete(key);
    setDismissed((d) => {
      const next = new Set(d);
      next.delete(key);
      return next;
    });
  }

  async function approve(entry: InboxEntry) {
    const item = entry.item;
    setBusy(item.id);
    setRowError(null);
    try {
      const res = await api.approveInboxItem(item.id);
      if (!res.ok) setRowError({ id: item.id, message: res.error ?? "That didn't go through. Try again." });
      read(entry);
      await fetchInbox();
    } catch {
      setRowError({ id: item.id, message: "That didn't go through. Try again." });
    } finally {
      setBusy(null);
    }
  }

  async function runAgain(entry: InboxEntry) {
    if (!entry.item.task_id) return;
    read(entry);
    setRerun((s) => new Set(s).add(entry.item.id));
    await runScheduleNow(entry.item.task_id);
  }

  async function clearAll() {
    const ok = await ask({
      title: "Clear your inbox?",
      body: "Every message here is deleted, including steps waiting for your OK. The conversations they came from stay in your chats.",
      confirmLabel: "Clear inbox",
      variant: "danger",
    });
    if (!ok) return;
    for (const { handle } of timers.current.values()) window.clearTimeout(handle);
    timers.current.clear();
    setDismissed(new Set());
    await deleteItems(inboxItems.map((i) => i.id));
  }

  const now = Date.now();
  const waiting = entries.filter((e) => asksOk(e.item));
  const rest = entries.filter((e) => !asksOk(e.item));
  const visible = rest.slice(0, shown);
  const groups = [
    { label: "Today", entries: visible.filter((e) => isToday(e.item.created_at, now)) },
    { label: "Earlier", entries: visible.filter((e) => !isToday(e.item.created_at, now)) },
  ].filter((g) => g.entries.length > 0);
  const unread = entries.filter((e) => e.unread).length;

  function row(entry: InboxEntry) {
    const item = entry.item;
    if (dismissed.has(item.id)) {
      return (
        <li key={item.id} className="flex items-center justify-between gap-3 px-5 py-3 text-[13px] text-ink-muted">
          <span className="min-w-0 truncate">
            {asksOk(item) ? "Skipped" : "Dismissed"} &ldquo;{asksOk(item) ? stepOf(item) : item.title}&rdquo;
          </span>
          <button
            type="button"
            onClick={() => undo(item.id)}
            className="press ring-focus shrink-0 rounded-md px-2 py-1 font-medium text-ink transition-colors duration-150 ease-out hover:bg-state-hover"
          >
            Undo
          </button>
        </li>
      );
    }
    const task = item.task_id ? taskById.get(item.task_id) : undefined;
    const crewId = task?.crew_id || (item.chat_id ? chatCrew.get(item.chat_id) : undefined);
    return (
      <Message
        key={item.id}
        entry={entry}
        source={task?.title}
        member={crewId ? crew.find((c) => c.id === crewId) : undefined}
        time={shortTime(item.created_at, now)}
        busy={busy === item.id}
        rerun={rerun.has(item.id)}
        error={rowError?.id === item.id ? rowError.message : undefined}
        onRead={() => read(entry)}
        onDismiss={() => dismiss(entry)}
        onApprove={() => void approve(entry)}
        onRunAgain={() => void runAgain(entry)}
        onOpenChat={(draft) => {
          read(entry);
          void openChat(item.chat_id!);
          // Filled in, not sent: the user reads it and presses Send, and the step asks for its OK as usual.
          if (draft) useApp.setState({ draftInject: { chatId: item.chat_id!, text: draft, nonce: Date.now() } });
        }}
      />
    );
  }

  return (
    <PageShell
      title="Inbox"
      subtitle={
        waiting.length > 0
          ? `${waiting.length === 1 ? "One step is" : `${waiting.length} steps are`} waiting for your OK.`
          : unread > 0
            ? `${unread} new ${unread === 1 ? "message" : "messages"} from zWork.`
            : "What zWork has to tell you: results from scheduled tasks and steps that need your OK."
      }
      actions={
        entries.length > 0 ? (
          <>
            {unread > 0 && (
              <Button icon={<CheckCheck />} onClick={() => void markAllRead()}>
                Mark all read
              </Button>
            )}
            <Button icon={<Trash2 />} onClick={() => void clearAll()}>
              Clear inbox
            </Button>
          </>
        ) : undefined
      }
    >
      {confirmNode}
      {entries.length === 0 ? (
        <EmptyState
          icon={<Logo size={22} muted />}
          title="Nothing new"
          body="When a scheduled task finishes, or zWork needs a decision from you, it writes to you here."
          action={
            <Button icon={<CalendarClock />} onClick={() => setView("scheduled")}>
              Schedule a task
            </Button>
          }
        />
      ) : (
        <>
          {waiting.length > 0 && (
            <section aria-label="Needs your OK">
              <SectionHeading
                title="Needs your OK"
                description="zWork stopped before these steps because nobody was there to say yes."
                className="mt-0"
              />
              <ListGroup>{waiting.map(row)}</ListGroup>
            </section>
          )}
          {groups.map((g, i) => (
            <section key={g.label} aria-label={g.label}>
              <SectionHeading title={g.label} className={i === 0 && waiting.length === 0 ? "mt-0" : undefined} />
              <ListGroup>{g.entries.map(row)}</ListGroup>
            </section>
          ))}
          {rest.length > shown && (
            <div className="mt-4 flex justify-center">
              <Button onClick={() => setShown((n) => n + PAGE * 2)}>Show older messages</Button>
            </div>
          )}
        </>
      )}
    </PageShell>
  );
}

/** One message from zWork: who it's from, the headline, the body, what you can do. */
function Message({
  entry,
  source,
  member,
  time,
  busy,
  rerun,
  error,
  onRead,
  onDismiss,
  onApprove,
  onRunAgain,
  onOpenChat,
}: {
  entry: InboxEntry;
  source?: string;
  member?: CrewMember;
  time: string;
  busy: boolean;
  rerun: boolean;
  error?: string;
  onRead: () => void;
  onDismiss: () => void;
  onApprove: () => void;
  onRunAgain: () => void;
  onOpenChat: (draft?: string) => void;
}) {
  const { item, unread } = entry;
  const [open, setOpen] = useState(false);
  const asks = asksOk(item);
  const pending = !!item.pending_action;
  const skipped = asks && !pending;
  const title = asks ? stepOf(item) : item.title;
  const body = useMemo(() => normalizeBody((skipped ? okNote(item) : item.body).trim()), [item, skipped]);
  const long = isLong(body);
  const repeats = entry.ids.length;
  const bodyId = `msg-${item.id}`;

  return (
    <li className="group/msg relative flex gap-3.5 px-5 py-4">
      {/* Marks real state: this message hasn't been read yet. */}
      {unread && <span aria-hidden className="absolute left-2 top-[1.75rem] h-1.5 w-1.5 rounded-full bg-accent" />}
      <div className="shrink-0 pt-0.5">
        {member ? (
          <CrewAvatar member={member} size={30} />
        ) : (
          <span className="grid h-[30px] w-[30px] place-items-center rounded-full border border-line bg-paper-sunken text-ink">
            <Logo size={17} />
          </span>
        )}
      </div>

      <div className="min-w-0 flex-1">
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            <h3
              className={`text-balance break-words text-[14px] leading-5 ${unread || asks ? "font-semibold text-ink" : "font-medium text-ink-soft"}`}
            >
              {unread && <span className="sr-only">Unread: </span>}
              {title}
            </h3>
            <p className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[12px] leading-4 text-ink-muted">
              {item.kind === "error" && (
                <>
                  <AlertTriangle aria-hidden className="h-3.5 w-3.5 shrink-0 text-error" />
                  <span className="shrink-0">Didn&rsquo;t finish{source ? "," : ""}</span>
                </>
              )}
              <span className="min-w-0 truncate" title={source}>
                {source ?? (item.chat_id ? "From a conversation" : "From zWork")}
              </span>
            </p>
          </div>
          <div className="flex shrink-0 items-center">
            {!asks && (
              <div className="flex items-center gap-0.5 opacity-0 transition-opacity duration-150 ease-out focus-within:opacity-100 group-hover/msg:opacity-100">
                {unread && (
                  <RowIconButton label="Mark read" onClick={onRead}>
                    <Check />
                  </RowIconButton>
                )}
                <RowIconButton label="Dismiss" onClick={onDismiss}>
                  <X />
                </RowIconButton>
              </div>
            )}
            <time
              dateTime={new Date(item.created_at).toISOString()}
              className="ml-1.5 whitespace-nowrap text-[12px] tabular-nums leading-5 text-ink-muted"
            >
              {time}
            </time>
          </div>
        </div>

        {body && (
          <div className="mt-2 max-w-[68ch]">
            <div
              id={bodyId}
              className={`text-[13px] text-ink-soft [&_ol]:!mb-2 [&_ol]:!space-y-0.5 [&_p]:!mb-2 [&_p]:!leading-[1.6] [&_ul]:!mb-2 [&_ul]:!space-y-0.5 [&_.sel-hug>*:last-child]:!mb-0 ${long && !open ? "max-h-[7.5rem] overflow-hidden" : ""}`}
            >
              <AssistantMarkdown content={body} />
            </div>
            {long && (
              <button
                type="button"
                aria-expanded={open}
                aria-controls={bodyId}
                onClick={() => {
                  if (!open) onRead();
                  setOpen(!open);
                }}
                className="press ring-focus -ml-1 mt-1 rounded-md px-1 py-0.5 text-[12.5px] font-medium text-ink transition-colors duration-150 ease-out hover:bg-state-hover"
              >
                {open ? "Show less" : "Show more"}
              </button>
            )}
          </div>
        )}

        {repeats > 1 && (
          <p className="mt-2 text-[12px] text-ink-muted">Posted {repeats} times. Dismiss removes every copy.</p>
        )}

        {error && (
          <p role="alert" className="mt-2 text-[13px] text-error">
            {error}
          </p>
        )}

        <div className="mt-3 flex flex-wrap items-center gap-2 empty:hidden">
          {pending && (
            <Button variant="primary" icon={<Check />} disabled={busy} onClick={onApprove}>
              {busy ? "Working…" : "Approve"}
            </Button>
          )}
          {skipped && item.chat_id && (
            <Button variant="primary" icon={<ArrowRight />} onClick={() => onOpenChat(`Go ahead with this step now: ${title}`)}>
              Do it in the chat
            </Button>
          )}
          {asks && <Button onClick={onDismiss}>Don&rsquo;t do this</Button>}
          {item.kind === "error" && item.task_id && (
            <Button variant="primary" icon={<RotateCw />} disabled={rerun} onClick={onRunAgain}>
              {rerun ? "Started again" : "Try again"}
            </Button>
          )}
          {item.files?.map((path) => (
            <Button key={path} icon={<FileText />} onClick={() => void api.openFile(path)}>
              Open {path.split(/[\\/]/).pop()}
            </Button>
          ))}
          {item.chat_id && !skipped && (
            <Button variant={item.kind === "question" ? "primary" : undefined} icon={<ArrowRight />} onClick={() => onOpenChat()}>
              {item.kind === "question"
                ? "Answer in chat"
                : item.kind === "error"
                  ? "See what happened"
                  : "Open conversation"}
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}
