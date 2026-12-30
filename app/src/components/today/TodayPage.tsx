import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  AudioLines,
  Mic,
  CalendarDays,
  CalendarRange,
  Check,
  CircleHelp,
  ExternalLink,
  Eye,
  EyeOff,
  LayoutGrid,
  MessageSquare,
  Moon,
  NotebookPen,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Shrink,
  Sparkles,
  Sun,
  Trash2,
  Video,
  X,
} from "lucide-react";
import { api, IS_WEB, type OvernightRun, type ScheduledTask, type TodayMeeting, type TodayResponse, type TodayWaiting } from "../../lib/api";
import { START_VIEW_KEY, useApp, type CalendarEvent } from "../../lib/store";
import { openMeetingNext, openNoteNext } from "../../lib/handoff";
import { startRecording, useRecorder } from "../../lib/meetingRecorder";
import { openExternal, timeAgo } from "../../lib/openExternal";
import { cn } from "../../lib/cn";
import { AssistantMarkdown } from "../Message";
import { IconButton } from "../IconButton";
import { Badge, Button, EmptyState, IconTile, OverflowMenu, RowIconButton, Segmented, Switch, useConfirm, type MenuItem } from "../page/Page";
import { WeekView } from "../scheduled/WeekView";
import { addDays, startOfWeek, weekItems } from "../scheduled/week";
import { DraftReply } from "./DraftReply";
import { Dashboard, type Block } from "./Dashboard";
import { loadLayout, saveLayout, type Layout } from "./layout";
import { NEW_WIDGET, TEMPLATES, WidgetFrame, startChat, useWidgets } from "./Widgets";
import { SpecWidget } from "./GenUI";
import { ChatHeatmap, TodayCard, WeekPulse, type SpanPick, type WeekPick } from "./Tiles";

function greeting(hour: number): string {
  if (hour < 5) return "Good evening";
  if (hour < 12) return "Good morning";
  if (hour < 18) return "Good afternoon";
  return "Good evening";
}

function clock(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function meetingTime(m: TodayMeeting): string {
  if (m.all_day) return "All day";
  const start = clock(m.start);
  const end = m.end ? clock(m.end) : "";
  return end ? `${start} – ${end}` : start;
}

/** Started, on now, or later today. */
function meetingPhase(m: TodayMeeting, now: number): "past" | "now" | "next" {
  if (m.all_day) return "next";
  const start = new Date(m.start).getTime();
  const end = m.end ? new Date(m.end).getTime() : start + 30 * 60_000;
  if (now >= end) return "past";
  if (now >= start) return "now";
  return "next";
}

function people(m: TodayMeeting, me: string | null): string {
  const others = m.attendees.filter((a) => a.email !== me);
  if (others.length === 0) return "";
  const names = others.map((a) => a.name || a.email.split("@")[0]);
  return names.length <= 3 ? names.join(", ") : `${names.slice(0, 2).join(", ")} and ${names.length - 2} more`;
}

/// Mail is not part of the shipped app yet (its work continues on the `develop`
/// branch), so Home treats Gmail as not connected: no "waiting on you" list,
/// no recent mail under a meeting, no prompt to connect Gmail.
function withoutMail(d: TodayResponse): TodayResponse {
  return {
    ...d,
    mail: { ...d.mail, configured: false, connected: false, needs_reauth: false, email: null },
    meetings: d.meetings.map((m) => ({ ...m, related_mail: [] })),
  };
}

/** Built-in blocks the user can take off Home and put back. */
const BUILT_IN: Record<string, string> = {
  today: "Today",
  pulse: "Week at a glance",
  meetings: "Today's meetings",
  overnight: "Overnight",
  week: "This week",
  activity: "Your chats",
  starter: "Add a widget",
};

const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const hhmm = (s: string) => {
  const d = new Date(s);
  return Number.isNaN(d.getTime()) ? null : `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};

/** Google meetings around this week, in the shape the week reads (meetings saved in zWork are already in `events`). */
function googleEvents(meetings: TodayMeeting[]): CalendarEvent[] {
  return meetings
    .filter((m) => m.source === "google")
    .map((m) => ({
      id: `g-${m.id}`,
      title: m.title,
      date: iso(new Date(m.start)),
      created_at: 0,
      start_time: m.all_day ? null : hhmm(m.start),
      end_time: m.all_day || !m.end ? null : hhmm(m.end),
    }));
}

/** The chat request behind "Plan my week": what's already on the calendar, in plain lines. */
function planPrompt(tasks: ScheduledTask[], events: CalendarEvent[], now: number): string {
  const start = startOfWeek(new Date(now));
  const days = weekItems(tasks, events, start, now);
  const lines = days.flatMap((items, i) => {
    const day = addDays(start, i).toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
    return items
      .filter((x) => !x.past)
      .map((x) => {
        const title = x.kind === "meeting" ? x.event.title : x.task.title;
        const time = x.kind === "repeat" ? "repeats" : x.at === null ? "all day" : new Date(x.at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
        return `- ${day}, ${time}: ${title}`;
      });
  });
  return lines.length > 0
    ? `Help me plan the rest of my week. This is already on my calendar:\n${lines.join("\n")}\n\nWhere do I have room, and what should I put there? What I need to get done: `
    : "Help me plan my week. Nothing is on my calendar yet. What I need to get done: ";
}

export function TodayPage() {
  const setView = useApp((s) => s.setView);
  const openChat = useApp((s) => s.openChat);
  const tasks = useApp((s) => s.scheduledTasks);
  const savedEvents = useApp((s) => s.events);
  const [data, setData] = useState<TodayResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const chats = useApp((s) => s.chatSummaries);
  const { widgets, remove, reload: reloadWidgets } = useWidgets();
  const [weekPick, setWeekPick] = useState<WeekPick>("this");
  const [spanPick, setSpanPick] = useState<SpanPick>("3m");
  const [layout, setLayout] = useState(loadLayout);
  const [confirmDialog, askConfirm] = useConfirm();

  const load = useCallback(async (refresh = false) => {
    if (refresh) setLoading(true);
    try {
      setData(withoutMail(await api.today(refresh)));
      setError(null);
    } catch {
      setError("Couldn't load Home. The local service may still be starting.");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    const { fetchSchedules, fetchEvents } = useApp.getState();
    void fetchSchedules();
    void fetchEvents();
    // Pick up new meetings and finished runs while the page is open.
    const id = setInterval(() => void load(), 60_000);
    // Coming back to the window refreshes at once instead of waiting for the next tick.
    const back = () => {
      if (document.visibilityState !== "visible") return;
      void load();
      reloadWidgets();
    };
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      clearInterval(id);
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  }, [load, reloadWidgets]);

  const update = (l: Layout) => {
    setLayout(l);
    saveLayout(l);
  };
  const hide = (id: string) => update({ ...layout, hidden: [...layout.hidden, id] });
  const show = (id: string) => update({ ...layout, hidden: layout.hidden.filter((x) => x !== id), order: [...layout.order.filter((x) => x !== id), id] });
  const fitItem = (id: string): MenuItem[] =>
    layout.size[id]?.h !== undefined
      ? [{ label: "Fit to content", icon: <Shrink />, onSelect: () => update({ ...layout, size: { ...layout.size, [id]: { w: layout.size[id].w } } }) }]
      : [];
  const hideItem = (id: string): MenuItem => ({ label: "Hide from Home", icon: <EyeOff />, onSelect: () => hide(id), divider: fitItem(id).length > 0 });

  const now = data?.now_ms ?? Date.now();
  const hour = new Date(now).getHours();
  const firstName = (data?.name ?? "").split(" ")[0];
  const title = firstName ? `${greeting(hour)}, ${firstName}` : greeting(hour);
  const events = data ? [...savedEvents, ...googleEvents(data.week_meetings ?? data.meetings)] : savedEvents;

  const blocks: Block[] = [];
  if (data) {
    const todayItems = weekItems(tasks, events, startOfWeek(new Date(now)), now)[(new Date(now).getDay() + 6) % 7] ?? [];
    blocks.push({
      id: "today",
      title: BUILT_IN.today,
      tone: "ink",
      menu: [...fitItem("today"), hideItem("today")],
      children: <TodayCard data={data} now={now} jobsToday={todayItems.filter((x) => x.kind !== "meeting").length} />,
    });
    blocks.push({
      id: "pulse",
      title: BUILT_IN.pulse,
      actions: (
        <Segmented
          label="Which week"
          value={weekPick}
          onChange={setWeekPick}
          options={[
            { value: "this", label: "This" },
            { value: "next", label: "Next" },
          ]}
        />
      ),
      menu: [...fitItem("pulse"), hideItem("pulse")],
      children: <WeekPulse tasks={tasks} events={events} now={now} pick={weekPick} />,
    });
    const upcoming = data.meetings.filter((m) => meetingPhase(m, now) !== "past");
    blocks.push({
      id: "meetings",
      title: BUILT_IN.meetings,
      meta: upcoming.length > 0 ? `${upcoming.length} to go` : undefined,
      menu: [...fitItem("meetings"), hideItem("meetings")],
      children: <Meetings data={data} now={now} onChanged={() => void load()} onConnect={() => setView("connectors")} />,
    });
    if (data.mail.connected) {
      blocks.push({
        id: "waiting",
        title: "Waiting on you",
        meta: data.waiting.length || undefined,
        menu: [...fitItem("waiting"), hideItem("waiting")],
        children: <WaitingOnYou data={data} onChanged={() => void load()} />,
      });
    }
    blocks.push({
      id: "overnight",
      title: data.overnight.label,
      meta: data.overnight.runs.length || undefined,
      menu: [...fitItem("overnight"), hideItem("overnight")],
      children: <Overnight runs={data.overnight.runs} onOpenChat={(id) => void openChat(id)} onOpenInbox={() => setView("inbox")} />,
    });
    blocks.push({
      id: "week",
      title: BUILT_IN.week,
      menu: [...fitItem("week"), hideItem("week")],
      children: (
        <div className="px-4 pb-4">
          <WeekView
            embedded
            actions={
              <Button icon={<CalendarRange />} onClick={() => startChat(planPrompt(tasks, events, now))}>
                Plan my week
              </Button>
            }
            tasks={tasks} events={events} onOpenTask={() => setView("scheduled")} onStartChat={() => startChat("")} />
        </div>
      ),
    });
    blocks.push({
      id: "activity",
      title: BUILT_IN.activity,
      actions: (
        <Segmented
          label="How far back"
          value={spanPick}
          onChange={setSpanPick}
          options={[
            { value: "3m", label: "3 mo" },
            { value: "6m", label: "6 mo" },
          ]}
        />
      ),
      menu: [...fitItem("activity"), hideItem("activity")],
      children: <ChatHeatmap chats={chats} now={now} pick={spanPick} />,
    });
  }
  for (const w of widgets ?? []) {
    blocks.push({
      id: `widget:${w.id}`,
      title: w.title,
      actions: (
        <IconButton size="sm" label={`Change ${w.title}`} icon={<Pencil />} onClick={() => startChat(`Change my "${w.title}" widget (id ${w.id}): `)} />
      ),
      menu: [
        { label: "Change in chat", icon: <Pencil />, onSelect: () => startChat(`Change my "${w.title}" widget (id ${w.id}): `) },
        ...fitItem(`widget:${w.id}`),
        {
          label: "Remove widget",
          icon: <Trash2 />,
          danger: true,
          divider: true,
          onSelect: async () => {
            const ok = await askConfirm({ title: `Remove “${w.title}”?`, body: "It goes away for good. You can ask zWork to make it again.", confirmLabel: "Remove" });
            if (ok) void remove(w.id);
          },
        },
      ],
      children: w.ui ? <SpecWidget spec={w.ui} /> : <WidgetFrame widget={w} />,
    });
  }
  if (widgets && widgets.length === 0) {
    blocks.push({ id: "starter", title: BUILT_IN.starter, menu: [hideItem("starter")], children: <Starter /> });
  }

  const hiddenHere = layout.hidden.filter((id) => id in BUILT_IN && (id !== "starter" || widgets?.length === 0));
  const addItems: MenuItem[] = [
    ...hiddenHere.map((id) => ({ label: `Show ${BUILT_IN[id].toLowerCase()}`, icon: <Eye />, onSelect: () => show(id) })),
    ...TEMPLATES.map((t, i) => ({ label: t.label, icon: <LayoutGrid />, onSelect: () => startChat(t.prompt), divider: i === 0 && hiddenHere.length > 0 })),
    { label: "Describe your own", icon: <MessageSquare />, onSelect: () => startChat(NEW_WIDGET) },
    { label: "Reset layout", icon: <RotateCcw />, onSelect: () => update({ order: [], size: {}, hidden: [] }), divider: true },
  ];

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-paper">
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto flex min-h-full w-full max-w-[1180px] flex-col px-6 pb-16 pt-8">
          <header className="mb-5 flex flex-wrap items-end justify-between gap-3">
            <div className="min-w-0">
              <h1 className="text-[22px] font-semibold tracking-tight text-ink">{title}</h1>
              <p className="mt-0.5 text-[13px] text-ink-soft">{data ? summary(data, now) : dateLine(now)}</p>
            </div>
            <div className="flex items-center gap-1.5">
              <OverflowMenu items={addItems} trigger={{ text: "Add to Home", icon: <Plus /> }} className="w-52" />
              <IconButton
                variant="outline"
                label="Refresh"
                icon={<RefreshCw className={cn(loading && "animate-spin")} />}
                onClick={() => void load(true)}
                disabled={loading}
              />
            </div>
          </header>

          {error && !data && (
            <EmptyState icon={<AlertTriangle />} title="Home didn't load" body={error} action={<Button onClick={() => void load(true)}>Try again</Button>} />
          )}

          {data && <Dashboard blocks={blocks} layout={layout} onLayout={update} />}
          {data && <Preferences data={data} onChanged={() => void load()} />}
          {confirmDialog}
        </div>
      </div>
    </div>
  );
}

const dateLine = (now: number) => new Date(now).toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" });

/** The date, then the one fact worth knowing first. */
function summary(d: TodayResponse, now: number): string {
  const next = d.meetings.find((m) => !m.all_day && meetingPhase(m, now) !== "past");
  const needs = d.overnight.runs.filter((r) => r.status !== "done").length;
  const facts = [
    next && (meetingPhase(next, now) === "now" ? `${next.title} is on now.` : `Next up: ${next.title} at ${clock(next.start)}.`),
    !next && d.calendar.state === "connected" && "No more meetings today.",
    needs > 0 && (needs === 1 ? "One overnight job needs a look." : `${needs} overnight jobs need a look.`),
  ].filter(Boolean);
  return [`${dateLine(now)}.`, ...facts].join(" ");
}

/** Shown while there are no widgets yet: what a widget is, and a few to start from. */
function Starter() {
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 px-3.5 pb-3.5">
      <p className="min-w-[220px] flex-1 text-[12.5px] leading-relaxed text-ink-soft">
        Describe a widget in chat and zWork builds it here. Start from one of these, or say what you want.
      </p>
      <div className="flex flex-wrap gap-1.5">
        {TEMPLATES.map((t) => (
          <Button key={t.label} onClick={() => startChat(t.prompt)}>
            {t.label}
          </Button>
        ))}
        <Button variant="primary" icon={<Plus />} onClick={() => startChat(NEW_WIDGET)}>
          Describe your own
        </Button>
      </div>
    </div>
  );
}

// ─── Meetings ────────────────────────────────────────────────────────────────

/** Today's meetings as one list: time, who, and the one or two things to do before each. */
function Meetings({ data, now, onChanged, onConnect }: { data: TodayResponse; now: number; onChanged: () => void; onConnect: () => void }) {
  const setView = useApp((s) => s.setView);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<{ id: string; message: string } | null>(null);
  const me = data.mail.email?.toLowerCase() ?? null;
  const meetings = data.meetings;
  const recorder = useRecorder();

  /** Recording now ties itself to a meeting that's on, or starts within 10 minutes. */
  function canRecord(m: TodayMeeting, phase: ReturnType<typeof meetingPhase>) {
    if (IS_WEB || m.all_day || m.recording_id || recorder.phase !== "idle") return false;
    return phase === "now" || (phase === "next" && new Date(m.start).getTime() - now <= 10 * 60_000);
  }

  async function openNote(m: TodayMeeting) {
    let id = m.note_id;
    if (!id) {
      const res = await api.createNote({ title: noteTitle(m), meeting: m.note_ref });
      id = res.note?.id ?? null;
    }
    if (id) {
      openNoteNext(id);
      setView("notes");
    }
  }

  async function prep(m: TodayMeeting) {
    setBusy(m.id);
    setError(null);
    try {
      const res = await api.todayPrep(m.note_ref);
      if (!res.ok || !res.note) {
        setError({ id: m.id, message: res.error ?? "Couldn't prepare a brief." });
        return;
      }
      onChanged();
      openNoteNext(res.note.id);
      setView("notes");
    } catch {
      setError({ id: m.id, message: "Couldn't prepare a brief." });
    } finally {
      setBusy(null);
    }
  }

  if (meetings.length === 0) {
    return (
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3.5 pb-3.5">
        <p className="min-w-0 flex-1 text-[12.5px] text-ink-soft">
          {data.calendar.state === "not_connected"
            ? "Connect Google Calendar to see today's meetings here."
            : data.calendar.state === "error"
              ? data.calendar.error
              : "Nothing on your calendar today."}
        </p>
        {data.calendar.state === "not_connected" && (
          <Button icon={<CalendarDays />} onClick={onConnect}>
            Connect
          </Button>
        )}
      </div>
    );
  }

  return (
    <ul className="divide-y divide-line-soft border-t border-line-soft">
      {meetings.map((m) => {
        const phase = meetingPhase(m, now);
        const isOpen = open === m.id;
        const who = people(m, me);
        const video = !!m.link && (m.link.includes("meet.google") || m.link.includes("zoom"));
        return (
          <li key={`${m.id}-${m.start}`}>
            <div className="flex items-center gap-3 py-2 pl-3.5 pr-2">
              <div className={cn("w-[64px] shrink-0 text-[12px] tabular-nums", phase === "past" ? "text-ink-soft" : "text-ink")}>
                {m.all_day ? "All day" : clock(m.start)}
              </div>
              <button
                type="button"
                onClick={() => setOpen(isOpen ? null : m.id)}
                aria-expanded={isOpen}
                title={`${m.title}, ${meetingTime(m)}`}
                className="ring-focus min-w-0 flex-1 rounded-md text-left"
              >
                <div className={cn("flex items-center gap-1.5 truncate text-[13px] font-medium", phase === "past" ? "text-ink-soft" : "text-ink")}>
                  <span className="truncate">{m.title}</span>
                  {phase === "now" && <Badge tone="success">Now</Badge>}
                </div>
                <div className="truncate text-[12px] text-ink-soft">
                  {[who, m.location].filter(Boolean).join(", ") || (m.source === "zwork" ? "On your zWork calendar" : "Just you")}
                </div>
              </button>
              <div className="flex shrink-0 items-center">
                {m.link && phase !== "past" && (
                  <RowIconButton label={video ? `Join ${m.title}` : `Open ${m.title}`} onClick={() => void openExternal(m.link!)}>
                    {video ? <Video /> : <ExternalLink />}
                  </RowIconButton>
                )}
                {phase !== "past" && (data.mail.connected || m.past_notes.length > 0) && (
                  <RowIconButton label={busy === m.id ? "Preparing a brief" : "Prep me for this"} disabled={busy === m.id} onClick={() => void prep(m)}>
                    {busy === m.id ? <RefreshCw className="animate-spin" /> : <Sparkles />}
                  </RowIconButton>
                )}
                {canRecord(m, phase) && (
                  <RowIconButton
                    label={`Record ${m.title}`}
                    onClick={() => {
                      void startRecording(m.id);
                      setView("meetings");
                    }}
                  >
                    <Mic />
                  </RowIconButton>
                )}
                {m.recording_id && (
                  <RowIconButton
                    label={`Open the recording of ${m.title}`}
                    onClick={() => {
                      openMeetingNext(m.recording_id!);
                      setView("meetings");
                    }}
                  >
                    <AudioLines />
                  </RowIconButton>
                )}
                <RowIconButton label={m.note_id ? "Open notes" : "Take notes"} onClick={() => void openNote(m)}>
                  <NotebookPen />
                </RowIconButton>
              </div>
            </div>
            {error?.id === m.id && <p className="px-3.5 pb-2 pl-[90px] text-[12px] text-error">{error.message}</p>}
            {isOpen && (
              <div className="space-y-1 pb-2.5 pl-[90px] pr-3.5 text-[12.5px]">
                <p className="tabular-nums text-ink-soft">{meetingTime(m)}</p>
                {m.past_notes.length === 0 ? (
                  <p className="text-ink-soft">No earlier notes about this one.</p>
                ) : (
                  <ul className="space-y-0.5">
                    {m.past_notes.map((n) => (
                      <li key={n.id}>
                        <button
                          type="button"
                          onClick={() => {
                            openNoteNext(n.id);
                            setView("notes");
                          }}
                          className="ring-focus w-full truncate rounded-md text-left text-ink-soft hover:text-ink"
                        >
                          <span className="font-medium">{n.title}</span>
                          {n.excerpt && <span className="text-ink-soft">: {n.excerpt}</span>}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function noteTitle(m: TodayMeeting): string {
  const d = new Date(m.start);
  const day = Number.isNaN(d.getTime()) ? "" : `, ${d.toLocaleDateString([], { month: "short", day: "numeric" })}`;
  return `${m.title}${day}`;
}

// ─── Waiting on you ──────────────────────────────────────────────────────────

function WaitingOnYou({ data, onChanged }: { data: TodayResponse; onChanged: () => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const waiting = data.waiting.filter((w) => !hidden.has(w.thread_id));

  if (!data.mail.connected) return null;

  async function dismiss(w: TodayWaiting) {
    setHidden((h) => new Set(h).add(w.thread_id));
    await api.todayDismiss(w.thread_id);
    onChanged();
  }

  return (
    <div>
      {waiting.length === 0 ? (
        <p className="px-3.5 pb-3.5 text-[12.5px] text-ink-soft">
          {data.mail.messages === 0 ? "Your mail is still syncing to this computer." : "Nothing in your inbox is waiting on an answer."}
        </p>
      ) : (
        <ul className="divide-y divide-line-soft border-t border-line-soft">
          {waiting.map((w) => {
            const isOpen = open === w.thread_id || (open === null && w.draft !== null && waiting[0].thread_id === w.thread_id);
            return (
              <li key={w.thread_id} className="group">
                <div className="flex items-center gap-3 px-3.5 py-2.5">
                  <IconTile tone={w.reason === "Asked you something" ? "info" : "neutral"}>
                    {w.reason === "Asked you something" ? <CircleHelp /> : <MessageSquare />}
                  </IconTile>
                  <button
                    type="button"
                    onClick={() => setOpen(isOpen ? "" : w.thread_id)}
                    aria-expanded={isOpen}
                    className="ring-focus min-w-0 flex-1 rounded-lg text-left"
                  >
                    <div className={cn("truncate text-[13px] text-ink", w.unread && "font-semibold")}>
                      {w.from_name || w.from_addr}
                      <span className="font-normal text-ink-soft"> · {w.subject || "(no subject)"}</span>
                    </div>
                    <div className="truncate text-[12px] text-ink-soft">
                      {w.reason}
                      {w.draft && <span className="text-success"> · Reply drafted</span>}
                      {!isOpen && w.snippet && <span className="text-ink-faint"> · {w.snippet}</span>}
                    </div>
                  </button>
                  <span className="shrink-0 text-[11.5px] text-ink-faint">{timeAgo(w.date_ms, data.now_ms)}</span>
                  <RowIconButton label="Doesn't need me" onClick={() => void dismiss(w)}>
                    <X />
                  </RowIconButton>
                </div>
                {isOpen && (
                  <div className="space-y-2.5 px-3.5 pb-3.5 pl-[58px]">
                    {w.snippet && <p className="max-w-[68ch] text-[12.5px] leading-relaxed text-ink-soft">&ldquo;{w.snippet}&rdquo;</p>}
                    <DraftReply threadId={w.thread_id} draft={w.draft} to={w.from_addr} canSend={data.can_send} onChanged={onChanged} />
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

// ─── Overnight ───────────────────────────────────────────────────────────────

function statusBadge(run: OvernightRun) {
  if (run.status === "failed") return <Badge tone="error">Didn't finish</Badge>;
  if (run.status === "needs_you") return <Badge tone="warning">Needs your OK</Badge>;
  return <Badge tone="success">Done</Badge>;
}

function Overnight({
  runs,
  onOpenChat,
  onOpenInbox,
}: {
  runs: OvernightRun[];
  onOpenChat: (chatId: string) => void;
  onOpenInbox: () => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <div>
      {runs.length === 0 ? (
        <p className="px-3.5 pb-3.5 text-[12.5px] text-ink-soft">
          No scheduled jobs ran. Jobs you schedule report here the next morning.
        </p>
      ) : (
        <ul className="divide-y divide-line-soft border-t border-line-soft">
          {runs.map((run) => {
            const isOpen = open === run.task_id;
            return (
              <li key={run.task_id}>
                <div className="flex items-center gap-3 px-3.5 py-2.5">
                  <IconTile tone={run.status === "failed" ? "error" : run.status === "needs_you" ? "warning" : "neutral"}>
                    {run.status === "done" ? <Check /> : run.status === "failed" ? <AlertTriangle /> : <Moon />}
                  </IconTile>
                  <button
                    type="button"
                    onClick={() => setOpen(isOpen ? null : run.task_id)}
                    aria-expanded={isOpen}
                    className="ring-focus min-w-0 flex-1 rounded-lg text-left"
                  >
                    <div className="truncate text-[13px] font-semibold text-ink">{run.title}</div>
                    <div className="truncate text-[12px] text-ink-soft">
                      <span className="tabular-nums">{new Date(run.ran_at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}</span>
                      {", "}
                      {run.headline ?? "Ran"}
                    </div>
                  </button>
                  {statusBadge(run)}
                </div>
                {isOpen && (
                  <div className="space-y-3 px-3.5 pb-3.5 pl-[58px]">
                    {run.summary && (
                      <div className="max-w-[68ch] text-[13px] text-ink-soft">
                        <AssistantMarkdown content={run.summary} />
                      </div>
                    )}
                    {run.sources.length > 0 && (
                      <div>
                        <div className="mb-1 text-[12px] font-medium text-ink-soft">What it checked</div>
                        <ul className="space-y-0.5">
                          {run.sources.map((s, i) => (
                            <li key={i} className="truncate text-[12.5px] text-ink-soft">
                              {s.url ? (
                                <button type="button" className="ring-focus rounded text-left hover:text-ink hover:underline" onClick={() => void openExternal(s.url!)}>
                                  {s.label}
                                </button>
                              ) : (
                                s.label
                              )}
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}
                    <div className="flex gap-2">
                      {run.chat_id && <Button onClick={() => onOpenChat(run.chat_id!)}>See the full run</Button>}
                      {run.status === "needs_you" && <Button variant="primary" onClick={onOpenInbox}>Open Inbox</Button>}
                    </div>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

// ─── Preferences ─────────────────────────────────────────────────────────────

function Preferences({ data, onChanged }: { data: TodayResponse; onChanged: () => void }) {
  const [startOnToday, setStartOnToday] = useState(() => {
    try {
      return window.localStorage.getItem(START_VIEW_KEY) !== "chat";
    } catch {
      return true;
    }
  });

  function toggleStart() {
    const next = !startOnToday;
    setStartOnToday(next);
    try {
      window.localStorage.setItem(START_VIEW_KEY, next ? "today" : "chat");
    } catch {}
  }

  return (
    <section className="mt-10 space-y-2 border-t border-line pt-4 text-[12.5px] text-ink-soft">
      <label className="flex items-center justify-between gap-3">
        <span className="flex items-center gap-2">
          <Sun className="h-3.5 w-3.5" /> Open zWork on Home
        </span>
        <Switch checked={startOnToday} onChange={toggleStart} label="Open zWork on Home" />
      </label>
      {data.mail.connected && (
        <label className="flex items-center justify-between gap-3">
          <span className="flex items-center gap-2">
            <Sparkles className="h-3.5 w-3.5" /> Draft replies to new mail that waits on me (up to 5 a day)
          </span>
          <Switch
            checked={data.auto_draft}
            onChange={() => void api.todaySettings({ auto_draft: !data.auto_draft }).then(onChanged)}
            label="Draft replies automatically"
          />
        </label>
      )}
    </section>
  );
}
