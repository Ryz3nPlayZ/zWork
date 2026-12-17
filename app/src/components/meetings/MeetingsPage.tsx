import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, AudioLines, CalendarDays, Check, Mic, MessageSquarePlus, PenLine, RotateCw, Square, Trash2 } from "lucide-react";
import { api, type MeetingsStatus, type Note, type NoteSummary, type PendingMeeting } from "../../lib/api";
import { clearRecorderError, startRecording, stopRecording, useRecorder } from "../../lib/meetingRecorder";
import { peekPendingMeeting, takePendingMeeting } from "../../lib/handoff";
import { timeAgo } from "../../lib/openExternal";
import { cn } from "../../lib/cn";
import { AssistantMarkdown } from "../Message";
import { startChat } from "../today/Widgets";
import { Button, EmptyState, IconTile, ListGroup, ListRow, PageShell, RowIconButton, SearchField, useConfirm } from "../page/Page";
import { RecordingDot, useElapsed } from "./Recording";

const MB = 1_000_000;

function startedLabel(ms: number): string {
  return new Date(ms).toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}

function pendingText(p: PendingMeeting): string {
  switch (p.stage) {
    case "downloading":
      return "Waiting for the speech model to finish downloading";
    case "transcribing":
      return p.progress ? `Turning speech into text, ${p.progress}%` : "Turning speech into text";
    case "writing":
      return "Writing the notes";
    case "failed":
      return p.error || "The notes couldn't be written.";
    default:
      return "zWork closed before the notes were written.";
  }
}

const busy = (p: PendingMeeting) => p.stage === "downloading" || p.stage === "transcribing" || p.stage === "writing";

/**
 * Meetings recorded in zWork. The microphone (and, on macOS and Windows, what
 * the computer plays) is turned into text on this computer; then the person's
 * chosen model writes up the notes.
 */
export function MeetingsPage() {
  const rec = useRecorder();
  const [meetings, setMeetings] = useState<NoteSummary[] | null>(null);
  const [status, setStatus] = useState<MeetingsStatus | null>(null);
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  // Home can send the person straight to one meeting's notes.
  const [openId, setOpenId] = useState<string | null>(peekPendingMeeting);
  useEffect(() => void takePendingMeeting(), []);
  const [confirmDialog, askFirst] = useConfirm();

  const load = useCallback(async () => {
    try {
      setMeetings((await api.listMeetings(debounced || undefined)).meetings);
    } catch {
      setMeetings([]);
    }
  }, [debounced]);

  const refreshStatus = useCallback(async () => {
    try {
      setStatus(await api.meetingsStatus());
    } catch {
      /* the backend is restarting; try on the next tick */
    }
  }, []);

  useEffect(() => {
    const t = setTimeout(() => setDebounced(query.trim()), 200);
    return () => clearTimeout(t);
  }, [query]);

  useEffect(() => {
    if (!openId) void load();
  }, [load, openId]);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus, rec.phase]);

  // Poll while something is moving: a download, or a recording being written up.
  const moving = !!status && (status.model.download.active || status.pending.some(busy));
  const pendingCount = status?.pending.length ?? 0;
  useEffect(() => {
    if (!moving) return;
    const t = setInterval(() => void refreshStatus(), 1000);
    return () => clearInterval(t);
  }, [moving, refreshStatus]);
  // A finished write-up leaves the pending list and joins the meetings.
  const lastPending = useRef(pendingCount);
  useEffect(() => {
    if (pendingCount < lastPending.current) void load();
    lastPending.current = pendingCount;
  }, [pendingCount, load]);

  async function remove(id: string, title: string) {
    const ok = await askFirst({
      title: `Delete "${title}"?`,
      body: "The notes and the recording are removed from this computer.",
      confirmLabel: "Delete",
    });
    if (!ok) return false;
    await api.deleteMeeting(id);
    void load();
    void refreshStatus();
    return true;
  }

  async function retry(id: string) {
    await api.retryMeeting(id);
    void refreshStatus();
  }

  if (openId) {
    return (
      <PageShell title="Meetings">
        <MeetingView id={openId} onBack={() => setOpenId(null)} onDelete={remove} />
        {confirmDialog}
      </PageShell>
    );
  }

  const recording = rec.phase === "recording" || rec.phase === "stopping";
  const download = status?.model.download;
  const needsModel = status && !status.model.ready;

  return (
    <PageShell
      title="Meetings"
      subtitle="Record a meeting and get notes with what was decided and who does what. Speech is turned into text on this computer."
      actions={
        !recording && (
          <Button
            variant="primary"
            icon={<Mic />}
            disabled={rec.phase === "starting"}
            onClick={() => void startRecording()}
          >
            {rec.phase === "starting" ? "Starting…" : "Record a meeting"}
          </Button>
        )
      }
      toolbar={<SearchField value={query} onChange={setQuery} placeholder="Search meetings" />}
    >
      {recording && <LiveCard />}

      {rec.error && (
        <div role="alert" className="mb-4 flex items-start gap-3 rounded-2xl border border-error/25 bg-error/10 px-4 py-3 text-[12.5px] text-error">
          <p className="min-w-0 flex-1 leading-5">{rec.error}</p>
          <button type="button" onClick={clearRecorderError} className="press ring-focus shrink-0 rounded-md px-1.5 font-medium hover:underline">
            Dismiss
          </button>
        </div>
      )}

      {needsModel && download && (download.active || download.error) ? (
        <ModelDownload done={download.done} total={download.total || status.model.bytes} error={download.error} />
      ) : needsModel && !recording ? (
        <p className="mb-4 text-[12.5px] leading-5 text-ink-muted">
          The first recording downloads a speech model ({Math.round(status.model.bytes / MB)} MB, once). After that, meetings are turned into text without leaving this computer.
        </p>
      ) : null}

      {status && status.pending.length > 0 && (
        <div className="mb-4">
          <ListGroup>
            {status.pending.map((p) => (
              <ListRow
                key={p.id}
                icon={
                  <IconTile tone={busy(p) ? "neutral" : "warning"}>
                    <AudioLines className={busy(p) ? "animate-typing motion-reduce:animate-none" : undefined} />
                  </IconTile>
                }
                title={`Recording from ${startedLabel(p.started_at)}`}
                meta={pendingText(p)}
                actions={
                  !busy(p) && (
                    <RowIconButton label="Delete recording" onClick={() => void remove(p.id, `the recording from ${startedLabel(p.started_at)}`)}>
                      <Trash2 />
                    </RowIconButton>
                  )
                }
                trailing={
                  !busy(p) && (
                    <Button icon={<RotateCw />} onClick={() => void retry(p.id)}>
                      Try again
                    </Button>
                  )
                }
              />
            ))}
          </ListGroup>
        </div>
      )}

      {meetings === null ? (
        <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>
      ) : meetings.length === 0 ? (
        recording || pendingCount > 0 ? null : (
          <EmptyState
            icon={<AudioLines />}
            title={debounced ? "No meetings match that search" : "No meetings yet"}
            body={
              debounced
                ? undefined
                : "Press record when a call or meeting starts. When you stop, zWork writes the summary, decisions and action items, with the full transcript below."
            }
            action={
              debounced ? undefined : (
                <Button icon={<Mic />} disabled={rec.phase === "starting"} onClick={() => void startRecording()}>
                  Record a meeting
                </Button>
              )
            }
          />
        )
      ) : (
        <ListGroup>
          {meetings.map((m) => (
            <ListRow
              key={m.id}
              icon={
                <IconTile>
                  <AudioLines />
                </IconTile>
              }
              title={m.title || "Meeting"}
              meta={m.excerpt || startedLabel(m.created_at)}
              trailing={<span>{timeAgo(m.created_at)}</span>}
              actions={
                <RowIconButton label="Delete meeting" onClick={() => void remove(m.id, m.title || "this meeting")}>
                  <Trash2 />
                </RowIconButton>
              }
              onClick={() => setOpenId(m.id)}
            />
          ))}
        </ListGroup>
      )}
      {confirmDialog}
    </PageShell>
  );
}

/** The recording in progress: the one loud thing on the page. */
function LiveCard() {
  const rec = useRecorder();
  const elapsed = useElapsed(rec.startedAt);
  const stopping = rec.phase === "stopping";
  return (
    <section
      aria-label="Recording in progress"
      className="mb-4 flex flex-wrap items-center gap-4 rounded-2xl border border-error/30 bg-error/10 px-5 py-4 animate-fade-in"
    >
      <RecordingDot className="h-3 w-3" />
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-3">
          <span className="text-[15px] font-semibold text-error">{stopping ? "Stopping…" : "Recording"}</span>
          <span className="text-[22px] font-semibold tabular-nums tracking-tight text-ink">{elapsed}</span>
        </div>
        <p className="mt-0.5 text-[12.5px] leading-5 text-ink-muted">
          {rec.systemAudio
            ? "Hearing your microphone and what your computer plays, so both sides of a call are in the notes."
            : "Hearing your microphone. Other people on a call are picked up only if your speakers are loud enough for the microphone."}
        </p>
      </div>
      <Button variant="danger" icon={<Square className="fill-current" />} disabled={stopping} onClick={() => void stopRecording()}>
        Stop and write notes
      </Button>
    </section>
  );
}

function ModelDownload({ done, total, error }: { done: number; total: number; error: string | null }) {
  const pct = total > 0 ? Math.min(100, Math.round((done / total) * 100)) : 0;
  if (error) {
    return (
      <div role="alert" className="mb-4 flex flex-wrap items-center gap-3 rounded-2xl border border-warning/30 bg-warning/10 px-4 py-3">
        <p className="min-w-0 flex-1 text-[12.5px] leading-5 text-ink">
          The speech model didn't finish downloading. Check the internet connection, then try again.
        </p>
        <Button icon={<RotateCw />} onClick={() => void api.downloadMeetingModel()}>
          Try again
        </Button>
      </div>
    );
  }
  return (
    <div className="mb-4 rounded-2xl border border-line bg-paper-raised px-4 py-3">
      <div className="flex items-baseline justify-between gap-3 text-[12.5px]">
        <span className="text-ink">Downloading the speech model (once)</span>
        <span className="tabular-nums text-ink-muted">
          {Math.round(done / MB)} of {Math.round(total / MB)} MB
        </span>
      </div>
      <div
        role="progressbar"
        aria-label="Speech model download"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        className="mt-2 h-1.5 overflow-hidden rounded-full bg-line"
      >
        <div className="h-full rounded-full bg-accent transition-[width] duration-500 ease-smooth" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

function MeetingView({
  id,
  onBack,
  onDelete,
}: {
  id: string;
  onBack: () => void;
  onDelete: (id: string, title: string) => Promise<boolean>;
}) {
  const [meeting, setMeeting] = useState<Note | null>(null);
  const [missing, setMissing] = useState(false);
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [saved, setSaved] = useState<"saved" | "saving" | "error">("saved");
  const dirty = useRef(false);
  const latest = useRef({ title: "", body: "" });

  useEffect(() => {
    let alive = true;
    void api.getMeeting(id).then(
      (r) => {
        if (!alive) return;
        if (r.ok && r.meeting) {
          setMeeting(r.meeting);
          setTitle(r.meeting.title);
          setBody(r.meeting.body);
          latest.current = { title: r.meeting.title, body: r.meeting.body };
        } else setMissing(true);
      },
      () => alive && setMissing(true),
    );
    return () => {
      alive = false;
    };
  }, [id]);

  // Edits save a moment after the last keystroke, on Done, and when leaving.
  const save = useCallback(async () => {
    if (!dirty.current) return;
    dirty.current = false;
    setSaved("saving");
    try {
      const r = await api.updateMeeting(id, latest.current);
      if (r.ok && r.meeting) setMeeting(r.meeting);
      // More typing while this save ran: that save is still to come.
      if (!dirty.current) setSaved(r.ok ? "saved" : "error");
    } catch {
      setSaved("error");
    }
  }, [id]);
  useEffect(() => {
    if (!dirty.current) return;
    const t = setTimeout(() => void save(), 800);
    return () => clearTimeout(t);
  }, [title, body, save]);
  useEffect(() => () => void save(), [save]);

  function edit(next: { title?: string; body?: string }) {
    if (next.title !== undefined) setTitle(next.title);
    if (next.body !== undefined) setBody(next.body);
    latest.current = { ...latest.current, ...next };
    dirty.current = true;
    setSaved("saving");
  }

  const back = (
    <button
      type="button"
      onClick={() => {
        void save();
        onBack();
      }}
      className="press ring-focus inline-flex h-7 items-center gap-1 rounded-md px-1.5 text-[12.5px] text-ink-muted hover:bg-state-hover hover:text-ink"
    >
      <ArrowLeft className="h-3.5 w-3.5" aria-hidden />
      All meetings
    </button>
  );

  if (missing) {
    return (
      <div>
        {back}
        <EmptyState compact icon={<AudioLines />} title="This meeting isn't here any more" body="It may have been deleted." />
      </div>
    );
  }
  if (!meeting) return <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>;

  return (
    <div>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        {back}
        <div className="flex items-center gap-1.5">
          {editing && (
            <span role="status" className="text-[11.5px] text-ink-muted">
              {saved === "saving" ? "Saving…" : saved === "error" ? "Couldn't save" : `Saved ${timeAgo(meeting.updated_at)}`}
            </span>
          )}
          <Button
            icon={editing ? <Check /> : <PenLine />}
            onClick={() => {
              if (editing) {
                // A blank title isn't saved; show the one the meeting keeps.
                if (!title.trim()) setTitle(meeting.title);
                void save();
              }
              setEditing((v) => !v);
            }}
          >
            {editing ? "Done" : "Edit notes"}
          </Button>
          {!editing && (
            <Button
              icon={<MessageSquarePlus />}
              onClick={() => startChat(`About my meeting "${meeting.title}": `)}
            >
              Ask zWork about this
            </Button>
          )}
          <RowIconButton
            label="Delete meeting"
            onClick={() => void onDelete(meeting.id, meeting.title).then((gone) => gone && onBack())}
          >
            <Trash2 />
          </RowIconButton>
        </div>
      </div>
      <article className="rounded-2xl border border-line bg-paper-raised px-6 py-5">
        {editing ? (
          <>
            <input
              value={title}
              onChange={(e) => edit({ title: e.target.value })}
              placeholder="Title"
              aria-label="Meeting title"
              className="w-full bg-transparent text-[19px] font-semibold tracking-tight text-ink placeholder:text-ink-faint focus:outline-none"
            />
            <textarea
              value={body}
              onChange={(e) => edit({ body: e.target.value })}
              aria-label="Meeting notes"
              autoFocus
              className="mt-3 min-h-[360px] w-full resize-y border-t border-line bg-transparent pt-3 font-mono text-[13px] leading-relaxed text-ink focus:outline-none"
            />
          </>
        ) : (
          <>
            <h2 className={cn("text-[19px] font-semibold tracking-tight text-ink", meeting.meeting ? "mb-1" : "mb-3")}>{title.trim() || meeting.title}</h2>
            {meeting.meeting && (
              <p className="mb-3 flex items-center gap-1.5 text-[12.5px] text-ink-muted">
                <CalendarDays className="h-3.5 w-3.5 shrink-0" aria-hidden />
                <span className="truncate">From your calendar: {meeting.meeting.title}</span>
              </p>
            )}
            <AssistantMarkdown content={body} />
          </>
        )}
      </article>
    </div>
  );
}
