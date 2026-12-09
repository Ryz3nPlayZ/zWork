import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CalendarDays,
  Check,
  CircleHelp,
  ExternalLink,
  Mail,
  MessageSquare,
  Moon,
  NotebookPen,
  RefreshCw,
  Sparkles,
  Sun,
  Video,
  X,
} from "lucide-react";
import { api, type OvernightRun, type TodayMeeting, type TodayResponse, type TodayWaiting } from "../../lib/api";
import { START_VIEW_KEY, useApp } from "../../lib/store";
import { openNoteNext, openThreadNext } from "../../lib/handoff";
import { openExternal, timeAgo } from "../../lib/openExternal";
import { cn } from "../../lib/cn";
import { AssistantMarkdown } from "../Message";
import { Badge, Button, EmptyState, IconTile, RowIconButton, SectionHeading, Switch } from "../page/Page";
import { DraftReply } from "./DraftReply";
import { Widgets } from "./Widgets";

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

export function TodayPage() {
  const setView = useApp((s) => s.setView);
  const openChat = useApp((s) => s.openChat);
  const [data, setData] = useState<TodayResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (refresh = false) => {
    if (refresh) setLoading(true);
    try {
      setData(await api.today(refresh));
      setError(null);
    } catch {
      setError("Couldn't load Home. The local service may still be starting.");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    // Pick up new mail and finished runs while the page is open.
    const id = setInterval(() => void load(), 60_000);
    return () => clearInterval(id);
  }, [load]);

  const now = data?.now_ms ?? Date.now();
  const hour = new Date(now).getHours();
  const firstName = (data?.name ?? "").split(" ")[0];
  const title = firstName ? `${greeting(hour)}, ${firstName}` : greeting(hour);
  const subtitle = new Date(now).toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" });

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-paper">
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto flex min-h-full w-full max-w-[960px] flex-col px-6 pb-16 pt-8">
          <header className="mb-2 flex flex-wrap items-end justify-between gap-3">
            <div className="min-w-0">
              <h1 className="text-[22px] font-semibold tracking-tight text-ink">{title}</h1>
              <p className="mt-0.5 text-[13px] text-ink-muted">{subtitle}</p>
            </div>
            <Button icon={<RefreshCw className={cn(loading && "animate-spin")} />} onClick={() => void load(true)} disabled={loading}>
              Refresh
            </Button>
          </header>

          {error && !data && (
            <EmptyState icon={<AlertTriangle />} title="Home didn't load" body={error} action={<Button onClick={() => void load(true)}>Try again</Button>} />
          )}

          {data && (
            <>
              <Setup data={data} onConnectMail={() => setView("mail")} onConnectCalendar={() => setView("connectors")} />
              {(data.calendar.state !== "not_connected" || data.meetings.length > 0) && (
                <Meetings data={data} now={now} onChanged={() => void load()} />
              )}
              <WaitingOnYou data={data} onChanged={() => void load()} />
              <Overnight runs={data.overnight.runs} label={data.overnight.label} onOpenChat={(id) => void openChat(id)} onOpenInbox={() => setView("inbox")} />
              <Widgets />
              <Preferences data={data} onChanged={() => void load()} />
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function Setup({
  data,
  onConnectMail,
  onConnectCalendar,
}: {
  data: TodayResponse;
  onConnectMail: () => void;
  onConnectCalendar: () => void;
}) {
  // No Google sign-in in this build means Gmail can't be connected here, so don't offer it.
  const mailMissing = data.mail.configured && (!data.mail.connected || data.mail.needs_reauth);
  const calendarMissing = data.calendar.state === "not_connected";
  if (!mailMissing && !calendarMissing) return null;
  return (
    <div className="mt-5 flex flex-wrap gap-2">
      {mailMissing && (
        <SetupChip
          icon={<Mail />}
          text={data.mail.needs_reauth ? "Google asked you to sign in to Gmail again" : "Connect Gmail to see what's waiting on you"}
          action={data.mail.needs_reauth ? "Sign in" : "Connect"}
          onClick={onConnectMail}
        />
      )}
      {calendarMissing && (
        <SetupChip icon={<CalendarDays />} text="Connect Google Calendar to see today's meetings" action="Connect" onClick={onConnectCalendar} />
      )}
    </div>
  );
}

function SetupChip({ icon, text, action, onClick }: { icon: React.ReactNode; text: string; action: string; onClick: () => void }) {
  return (
    <div className="flex items-center gap-2.5 rounded-xl border border-line bg-paper-raised py-1.5 pl-3 pr-1.5 text-[12.5px] text-ink-muted [&>svg]:h-3.5 [&>svg]:w-3.5">
      {icon}
      <span>{text}</span>
      <Button onClick={onClick}>{action}</Button>
    </div>
  );
}

// ─── Meetings ────────────────────────────────────────────────────────────────

function Meetings({ data, now, onChanged }: { data: TodayResponse; now: number; onChanged: () => void }) {
  const setView = useApp((s) => s.setView);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<{ id: string; message: string } | null>(null);
  const me = data.mail.email?.toLowerCase() ?? null;
  const meetings = data.meetings;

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

  const upcoming = meetings.filter((m) => meetingPhase(m, now) !== "past");
  const done = meetings.length - upcoming.length;

  return (
    <section>
      <SectionHeading
        title="Today's meetings"
        count={meetings.length || undefined}
        description={
          data.calendar.state === "error"
            ? data.calendar.error
            : meetings.length > 0 && upcoming.length === 0
              ? "That's all of them for today."
              : done > 0
                ? `${done} already done.`
                : undefined
        }
      />
      {meetings.length === 0 ? (
        <p className="rounded-2xl border border-dashed border-line-strong px-4 py-5 text-[12.5px] text-ink-muted">
          {data.calendar.state === "connected" ? "Nothing on your calendar today." : "No meetings to show."}
        </p>
      ) : (
        <ul className="space-y-2">
          {meetings.map((m) => {
            const phase = meetingPhase(m, now);
            const isOpen = open === m.id;
            const who = people(m, me);
            const extras = m.related_mail.length + m.past_notes.length;
            return (
              <li
                key={`${m.id}-${m.start}`}
                className={cn("rounded-2xl border border-line bg-paper-raised", phase === "past" && "opacity-60")}
              >
                <div className="flex items-center gap-3 px-3.5 py-3">
                  <div className="w-[92px] shrink-0 text-[12px] tabular-nums text-ink-muted">
                    {meetingTime(m)}
                    {phase === "now" && <div className="mt-0.5"><Badge tone="success">Now</Badge></div>}
                  </div>
                  <button
                    type="button"
                    onClick={() => setOpen(isOpen ? null : m.id)}
                    aria-expanded={isOpen}
                    className="ring-focus min-w-0 flex-1 rounded-lg text-left"
                  >
                    <div className="truncate text-[13.5px] font-semibold text-ink">{m.title}</div>
                    <div className="truncate text-[12px] text-ink-muted">
                      {[who, m.location].filter(Boolean).join(" · ") || (m.source === "zwork" ? "On your zWork calendar" : "Just you")}
                      {extras > 0 && !isOpen && (
                        <span className="text-ink-faint">
                          {" "}· {[m.related_mail.length && `${m.related_mail.length} email${m.related_mail.length > 1 ? "s" : ""}`, m.past_notes.length && `${m.past_notes.length} past note${m.past_notes.length > 1 ? "s" : ""}`].filter(Boolean).join(", ")}
                        </span>
                      )}
                    </div>
                  </button>
                  <div className="flex shrink-0 items-center gap-1.5">
                    {m.link && phase !== "past" && (
                      <Button icon={m.link.includes("meet.google") || m.link.includes("zoom") ? <Video /> : <ExternalLink />} onClick={() => void openExternal(m.link!)}>
                        {m.link.includes("meet.google") || m.link.includes("zoom") ? "Join" : "Open"}
                      </Button>
                    )}
                    {phase !== "past" && (data.mail.connected || m.past_notes.length > 0) && (
                      <Button icon={<Sparkles />} disabled={busy === m.id} onClick={() => void prep(m)}>
                        {busy === m.id ? "Preparing…" : "Prep me"}
                      </Button>
                    )}
                    <Button icon={<NotebookPen />} onClick={() => void openNote(m)}>
                      {m.note_id ? "Notes" : "Take notes"}
                    </Button>
                  </div>
                </div>
                {error?.id === m.id && <p className="px-3.5 pb-3 text-[12px] text-error">{error.message}</p>}
                {isOpen && (
                  <div className="space-y-3 border-t border-line px-3.5 py-3 pl-[118px]">
                    {m.related_mail.length > 0 && (
                      <div>
                        <div className="mb-1 text-[11.5px] font-medium uppercase tracking-wide text-ink-faint">Recent mail</div>
                        <ul className="space-y-1">
                          {m.related_mail.map((mail) => (
                            <li key={mail.thread_id}>
                              <button
                                type="button"
                                onClick={() => {
                                  openThreadNext(mail.thread_id);
                                  setView("mail");
                                }}
                                className="ring-focus w-full truncate rounded-md text-left text-[12.5px] text-ink-soft hover:text-ink"
                              >
                                <span className="font-medium">{mail.subject || "(no subject)"}</span>
                                <span className="text-ink-faint"> · {mail.from_name || mail.from_addr} · {timeAgo(mail.date_ms, now)}</span>
                              </button>
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {m.past_notes.length > 0 && (
                      <div>
                        <div className="mb-1 text-[11.5px] font-medium uppercase tracking-wide text-ink-faint">Notes from before</div>
                        <ul className="space-y-1">
                          {m.past_notes.map((n) => (
                            <li key={n.id}>
                              <button
                                type="button"
                                onClick={() => {
                                  openNoteNext(n.id);
                                  setView("notes");
                                }}
                                className="ring-focus w-full truncate rounded-md text-left text-[12.5px] text-ink-soft hover:text-ink"
                              >
                                <span className="font-medium">{n.title}</span>
                                {n.excerpt && <span className="text-ink-faint"> · {n.excerpt}</span>}
                              </button>
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {extras === 0 && (
                      <p className="text-[12.5px] text-ink-muted">
                        {data.mail.connected || !data.mail.configured ? "No recent mail or earlier notes about this one." : "Connect Gmail to see recent mail with these people."}
                      </p>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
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
    <section>
      <SectionHeading
        title="Waiting on you"
        count={waiting.length || undefined}
        description={
          waiting.length > 0
            ? "Mail that looks like it needs your answer. Replies are drafted for you and only go out when you send them."
            : undefined
        }
      />
      {waiting.length === 0 ? (
        <p className="rounded-2xl border border-dashed border-line-strong px-4 py-5 text-[12.5px] text-ink-muted">
          {data.mail.messages === 0 ? "Your mail is still syncing to this computer." : "Nothing in your inbox is waiting on an answer."}
        </p>
      ) : (
        <ul className="divide-y divide-line rounded-2xl border border-line bg-paper-raised">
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
                      <span className="font-normal text-ink-muted"> · {w.subject || "(no subject)"}</span>
                    </div>
                    <div className="truncate text-[12px] text-ink-muted">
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
    </section>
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
  label,
  onOpenChat,
  onOpenInbox,
}: {
  runs: OvernightRun[];
  label: string;
  onOpenChat: (chatId: string) => void;
  onOpenInbox: () => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <section>
      <SectionHeading
        title={label}
        count={runs.length || undefined}
        description={runs.length > 0 ? "What your scheduled jobs did, and where they looked." : undefined}
      />
      {runs.length === 0 ? (
        <p className="rounded-2xl border border-dashed border-line-strong px-4 py-5 text-[12.5px] text-ink-muted">
          No scheduled jobs ran. Jobs you schedule report here the next morning.
        </p>
      ) : (
        <ul className="divide-y divide-line rounded-2xl border border-line bg-paper-raised">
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
                    <div className="truncate text-[12px] text-ink-muted">
                      {run.headline ?? "Ran"}
                      {run.sources.length > 0 && <span className="text-ink-faint"> · checked {run.sources.length} source{run.sources.length > 1 ? "s" : ""}</span>}
                    </div>
                  </button>
                  <span className="shrink-0 text-[11.5px] text-ink-faint">
                    {new Date(run.ran_at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}
                  </span>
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
                        <div className="mb-1 text-[11.5px] font-medium uppercase tracking-wide text-ink-faint">What it checked</div>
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
    </section>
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
    <section className="mt-10 space-y-2 border-t border-line pt-4 text-[12.5px] text-ink-muted">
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
