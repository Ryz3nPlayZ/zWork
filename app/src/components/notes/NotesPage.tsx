import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, CalendarDays, Eye, NotebookPen, PenLine, Plus, Trash2 } from "lucide-react";
import { api, type Note, type NoteSummary } from "../../lib/api";
import { takePendingNote } from "../../lib/handoff";
import { timeAgo } from "../../lib/openExternal";
import { AssistantMarkdown } from "../Message";
import {
  Badge,
  Button,
  EmptyState,
  IconTile,
  ListGroup,
  ListRow,
  PageShell,
  RowIconButton,
  SearchField,
  useConfirm,
} from "../page/Page";

function meetingLabel(start: string): string {
  const d = new Date(start);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleString([], { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}

/**
 * Notes kept as Markdown files on this computer. zWork's assistant can search
 * and read them, and add to them, so what was said in a meeting is there the
 * next time it comes up.
 */
export function NotesPage() {
  const [notes, setNotes] = useState<NoteSummary[] | null>(null);
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [openId, setOpenId] = useState<string | null>(() => takePendingNote());
  const [confirmDialog, confirm] = useConfirm();

  const load = useCallback(async () => {
    try {
      const res = await api.listNotes(debounced || undefined);
      setNotes(res.notes);
    } catch {
      setNotes([]);
    }
  }, [debounced]);

  useEffect(() => {
    const t = setTimeout(() => setDebounced(query.trim()), 200);
    return () => clearTimeout(t);
  }, [query]);

  useEffect(() => {
    if (!openId) void load();
  }, [load, openId]);

  async function newNote() {
    const res = await api.createNote({ title: "Untitled note" });
    if (res.ok && res.note) setOpenId(res.note.id);
  }

  async function remove(n: NoteSummary) {
    const ok = await confirm({ title: `Delete "${n.title}"?`, body: "The note is removed from this computer.", confirmLabel: "Delete" });
    if (!ok) return;
    await api.deleteNote(n.id);
    void load();
  }

  if (openId) {
    return (
      <PageShell title="Notes">
        <NoteEditor
          id={openId}
          onBack={() => setOpenId(null)}
          onDeleted={() => setOpenId(null)}
          confirm={confirm}
        />
        {confirmDialog}
      </PageShell>
    );
  }

  return (
    <PageShell
      title="Notes"
      subtitle="Meeting notes and anything else you want zWork to remember. They're kept on this computer."
      actions={
        <Button variant="primary" icon={<Plus />} onClick={() => void newNote()}>
          New note
        </Button>
      }
      toolbar={<SearchField value={query} onChange={setQuery} placeholder="Search notes" />}
    >
      {notes === null ? (
        <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>
      ) : notes.length === 0 ? (
        <EmptyState
          icon={<NotebookPen />}
          title={debounced ? "No notes match that search" : "No notes yet"}
          body={
            debounced
              ? undefined
              : "Take notes from a meeting on Home, or start one here. zWork reads them when a person or a topic comes up again."
          }
          action={debounced ? undefined : <Button icon={<Plus />} onClick={() => void newNote()}>New note</Button>}
        />
      ) : (
        <ListGroup>
          {notes.map((n) => (
            <ListRow
              key={n.id}
              icon={<IconTile>{n.meeting ? <CalendarDays /> : <NotebookPen />}</IconTile>}
              title={n.title || "Untitled note"}
              meta={n.excerpt || (n.meeting ? meetingLabel(n.meeting.start) : "Empty")}
              trailing={
                <>
                  {n.meeting && <Badge>Meeting</Badge>}
                  <span>{timeAgo(n.updated_at)}</span>
                </>
              }
              actions={
                <RowIconButton label="Delete note" onClick={() => void remove(n)}>
                  <Trash2 />
                </RowIconButton>
              }
              onClick={() => setOpenId(n.id)}
            />
          ))}
        </ListGroup>
      )}
      {confirmDialog}
    </PageShell>
  );
}

type Confirm = (o: { title: string; body?: string; confirmLabel: string }) => Promise<boolean>;

function NoteEditor({
  id,
  onBack,
  onDeleted,
  confirm,
}: {
  id: string;
  onBack: () => void;
  onDeleted: () => void;
  confirm: Confirm;
}) {
  const [note, setNote] = useState<Note | null>(null);
  const [missing, setMissing] = useState(false);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [preview, setPreview] = useState(false);
  const [saved, setSaved] = useState<"saved" | "saving" | "error">("saved");
  const dirty = useRef(false);
  const latest = useRef({ title: "", body: "" });

  useEffect(() => {
    let alive = true;
    void api.getNote(id).then((res) => {
      if (!alive) return;
      if (res.ok && res.note) {
        setNote(res.note);
        setTitle(res.note.title);
        setBody(res.note.body);
        latest.current = { title: res.note.title, body: res.note.body };
        // A note with something in it opens to read; a blank one opens to write.
        setPreview(res.note.body.trim().length > 0);
      } else {
        setMissing(true);
      }
    });
    return () => {
      alive = false;
    };
  }, [id]);

  const save = useCallback(async () => {
    if (!dirty.current) return;
    dirty.current = false;
    setSaved("saving");
    try {
      const res = await api.updateNote(id, latest.current);
      setSaved(res.ok ? "saved" : "error");
      if (res.ok && res.note) setNote(res.note);
    } catch {
      setSaved("error");
    }
  }, [id]);

  // Save a moment after the last keystroke, and when leaving the note.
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

  async function remove() {
    const ok = await confirm({ title: `Delete "${title || "Untitled note"}"?`, body: "The note is removed from this computer.", confirmLabel: "Delete" });
    if (!ok) return;
    dirty.current = false;
    await api.deleteNote(id);
    onDeleted();
  }

  return (
    <div>
      <div className="mb-3 flex items-center gap-2">
        <button
          type="button"
          onClick={() => {
            void save();
            onBack();
          }}
          className="press ring-focus inline-flex h-7 items-center gap-1 rounded-md px-1.5 text-[12.5px] text-ink-muted hover:bg-state-hover hover:text-ink"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          All notes
        </button>
        <span className="flex-1" />
        {!missing && (
          <>
            <span className="text-[11.5px] text-ink-faint">
              {saved === "saving" ? "Saving…" : saved === "error" ? "Couldn't save" : note ? `Saved ${timeAgo(note.updated_at)}` : ""}
            </span>
            <Button icon={preview ? <PenLine /> : <Eye />} onClick={() => setPreview((v) => !v)}>
              {preview ? "Edit" : "Preview"}
            </Button>
            <RowIconButton label="Delete note" onClick={() => void remove()}>
              <Trash2 />
            </RowIconButton>
          </>
        )}
      </div>
      {missing ? (
        <EmptyState compact icon={<NotebookPen />} title="This note isn't here any more" />
      ) : !note ? (
        <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>
      ) : (
        <div className="rounded-2xl border border-line bg-paper-raised px-5 py-4">
          <input
            value={title}
            onChange={(e) => edit({ title: e.target.value })}
            placeholder="Title"
            aria-label="Note title"
            className="w-full bg-transparent text-[18px] font-semibold text-ink placeholder:text-ink-faint focus:outline-none"
          />
          {note.meeting && (
            <div className="mt-1 flex items-center gap-1.5 text-[12px] text-ink-muted">
              <CalendarDays className="h-3.5 w-3.5" />
              {note.meeting.title}
              {meetingLabel(note.meeting.start) && ` · ${meetingLabel(note.meeting.start)}`}
              {note.meeting.attendees.length > 0 && (
                <span className="truncate text-ink-faint"> · {note.meeting.attendees.join(", ")}</span>
              )}
            </div>
          )}
          <div className="mt-3 border-t border-line pt-3">
            {preview ? (
              body.trim() ? (
                <div className="text-[13.5px]">
                  <AssistantMarkdown content={body} />
                </div>
              ) : (
                <p className="text-[13px] text-ink-faint">Nothing written yet.</p>
              )
            ) : (
              <textarea
                value={body}
                onChange={(e) => edit({ body: e.target.value })}
                placeholder="Write in Markdown. Decisions, follow-ups, who said what…"
                aria-label="Note"
                autoFocus={!body}
                className="min-h-[360px] w-full resize-y bg-transparent font-mono text-[13px] leading-relaxed text-ink placeholder:text-ink-faint focus:outline-none"
              />
            )}
          </div>
        </div>
      )}
    </div>
  );
}
