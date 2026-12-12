import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, ArrowLeft, Inbox, Mail, Plug, RefreshCw, Trash2, Unplug } from "lucide-react";
import { api, type MailMessage, type MailStatus, type MailSummary } from "../../lib/api";
import { takePendingThread } from "../../lib/handoff";
import { useApp } from "../../lib/store";
import { openExternal, timeAgo } from "../../lib/openExternal";
import { cn } from "../../lib/cn";
import {
  Badge,
  Button,
  EmptyState,
  ListGroup,
  ListRow,
  OverflowMenu,
  PageShell,
  SearchField,
  Segmented,
  useConfirm,
} from "../page/Page";
import { DraftReply } from "../today/DraftReply";

type Folder = "inbox" | "unread" | "sent" | "all";

const PAGE = 50;

const FOLDERS: { value: Folder; label: string }[] = [
  { value: "inbox", label: "Inbox" },
  { value: "unread", label: "Unread" },
  { value: "sent", label: "Sent" },
  { value: "all", label: "All mail" },
];

function shortDate(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const today = new Date(now);
  if (d.toDateString() === today.toDateString()) {
    return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  }
  if (now - ms < 6 * 24 * 3600 * 1000) return d.toLocaleDateString([], { weekday: "short" });
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
}

function longDate(ms: number): string {
  return new Date(ms).toLocaleString([], {
    weekday: "short",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

function Avatar({ name }: { name: string }) {
  const letter = (name.trim()[0] ?? "?").toUpperCase();
  return (
    <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full border border-line bg-paper text-[12px] font-semibold text-ink-muted">
      {letter}
    </div>
  );
}

/**
 * A read-only view of the mail cached on this computer. Nothing here asks
 * Google; the sidecar keeps the cache current. Replies are drafts that only go
 * out when the user approves them.
 */
export function MailPage() {
  const [status, setStatus] = useState<MailStatus | null>(null);
  const [folder, setFolder] = useState<Folder>("inbox");
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [messages, setMessages] = useState<MailSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [hasMore, setHasMore] = useState(false);
  const [openThread, setOpenThread] = useState<string | null>(() => takePendingThread());
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmDialog, confirm] = useConfirm();
  const setView = useApp((s) => s.setView);

  const refreshStatus = useCallback(async () => {
    try {
      const s = await api.mailStatus();
      setStatus(s);
      return s;
    } catch {
      return null;
    }
  }, []);

  const load = useCallback(
    async (more = false, before?: number) => {
      setLoading(true);
      try {
        const res = await api.mailList({
          folder,
          q: debounced || undefined,
          limit: PAGE,
          before_ms: more ? before : undefined,
        });
        setMessages((prev) => (more ? [...prev, ...res.messages] : res.messages));
        setHasMore(res.messages.length >= PAGE);
      } catch {
        if (!more) setMessages([]);
      } finally {
        setLoading(false);
      }
    },
    [folder, debounced],
  );

  useEffect(() => {
    const t = setTimeout(() => setDebounced(query.trim()), 250);
    return () => clearTimeout(t);
  }, [query]);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    if (status?.connected) void load();
  }, [status?.connected, load]);

  // Pick up new mail the background sync brought in, and keep "synced" fresh.
  const lastSync = status?.sync.last_sync_at ?? null;
  const lastSyncSeen = useRef<number | null | undefined>(undefined);
  // Check often until the first sync after connecting has landed.
  const firstSync = !!status?.connected && (status.sync.running || !lastSync);
  useEffect(() => {
    const t = setInterval(() => void refreshStatus(), firstSync ? 3_000 : 30_000);
    return () => clearInterval(t);
  }, [refreshStatus, firstSync]);
  useEffect(() => {
    if (lastSync && lastSyncSeen.current !== undefined && lastSync !== lastSyncSeen.current && !openThread) void load();
    lastSyncSeen.current = lastSync;
  }, [lastSync, load, openThread]);

  // While the user signs in to Google in their browser.
  useEffect(() => {
    if (!connecting) return;
    const t = setInterval(async () => {
      const s = await refreshStatus();
      if (!s) return;
      if (s.connect.state === "done" || s.connect.state === "failed" || s.connected) {
        setConnecting(false);
        if (s.connect.state === "failed") setError(s.connect.error ?? "Google sign-in didn't finish.");
      }
    }, 2000);
    return () => clearInterval(t);
  }, [connecting, refreshStatus]);

  async function connect() {
    setError(null);
    const res = await api.mailConnect();
    if (!res.ok || !res.url) {
      setError(res.error ?? "Couldn't start Google sign-in.");
      return;
    }
    setConnecting(true);
    await openExternal(res.url);
  }

  async function syncNow() {
    setError(null);
    const res = await api.mailSync();
    if (!res.ok && res.error) setError(res.error);
    const s = await refreshStatus();
    if (s?.connected) void load();
  }

  async function clearCache() {
    const ok = await confirm({
      title: "Clear cached mail?",
      body: "This deletes the copy of your mail on this computer and pauses syncing. Nothing changes in Gmail. Sync now starts it again.",
      confirmLabel: "Clear cache",
    });
    if (!ok) return;
    await api.mailClear();
    setMessages([]);
    setOpenThread(null);
    await refreshStatus();
  }

  async function disconnect() {
    const ok = await confirm({
      title: "Disconnect Gmail?",
      body: "zWork signs out of Google and deletes the mail cached on this computer. Nothing changes in Gmail.",
      confirmLabel: "Disconnect",
    });
    if (!ok) return;
    await api.mailDisconnect();
    setMessages([]);
    setOpenThread(null);
    await refreshStatus();
  }

  if (!status) {
    return (
      <PageShell title="Mail">
        <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>
      </PageShell>
    );
  }

  if (!status.configured) {
    return (
      <PageShell title="Mail">
        <EmptyState
          icon={<Mail />}
          title="Gmail can't be connected here yet"
          body="This version of zWork can't sign in to Google for Mail. To have zWork read and answer your email now, connect Gmail in Settings, under Connected apps."
        />
      </PageShell>
    );
  }

  if (!status.connected && !status.sign_in) {
    return (
      <PageShell title="Mail">
        <EmptyState
          icon={<Mail />}
          title="Read your Gmail in zWork"
          body={`Connect Gmail in Connected apps. zWork then keeps a read-only copy of the last ${status.retention_days} days of your mail on this computer, so it can find things fast and answer from your mail. Replies only go out when you approve them.`}
          action={
            <Button variant="primary" icon={<Plug />} onClick={() => setView("connectors")}>
              Open Connected apps
            </Button>
          }
        />
      </PageShell>
    );
  }

  if (!status.connected) {
    return (
      <PageShell title="Mail">
        <EmptyState
          icon={<Mail />}
          title={connecting ? "Finish signing in to Google in your browser" : "Read your Gmail in zWork"}
          body={
            connecting
              ? "Come back here once Google says you can close the tab."
              : `zWork keeps a read-only copy of the last ${status.retention_days} days of your mail on this computer, so it can find things fast and answer from your mail. Replies only go out when you approve them.`
          }
          action={
            <div className="flex flex-col items-center gap-2">
              <Button variant="primary" icon={<Mail />} onClick={() => void connect()} disabled={connecting}>
                {connecting ? "Waiting for Google…" : "Connect Gmail"}
              </Button>
              {error && <p className="text-[12px] text-error">{error}</p>}
            </div>
          }
        />
        {confirmDialog}
      </PageShell>
    );
  }

  const subtitle = (
    <>
      {status.email} · {status.messages.toLocaleString()} messages from the last {status.retention_days} days
      {status.sync.running
        ? " · syncing…"
        : status.sync.last_sync_at
          ? ` · synced ${timeAgo(status.sync.last_sync_at)}`
          : ""}
    </>
  );

  return (
    <PageShell
      title="Mail"
      subtitle={subtitle}
      actions={
        <>
          <Button icon={<RefreshCw className={cn(status.sync.running && "animate-spin")} />} onClick={() => void syncNow()} disabled={status.sync.running}>
            Sync now
          </Button>
          <OverflowMenu
            items={[
              { label: "Clear cached mail", icon: <Trash2 />, onSelect: () => void clearCache() },
              // Through Connected apps, Gmail is disconnected there, not here.
              ...(status.source === "connection"
                ? []
                : [{ label: "Disconnect Gmail", icon: <Unplug />, onSelect: () => void disconnect(), danger: true }]),
            ]}
          />
        </>
      }
      toolbar={
        openThread ? undefined : (
          <>
            <Segmented label="Folder" options={FOLDERS} value={folder} onChange={setFolder} />
            <SearchField value={query} onChange={setQuery} placeholder="Search mail" />
          </>
        )
      }
    >
      {status.needs_reauth && (
        <Banner
          text="Google signed zWork out, so mail isn't syncing. Sign in again to pick up new mail."
          action={<Button onClick={() => void connect()} disabled={connecting}>{connecting ? "Waiting for Google…" : "Sign in again"}</Button>}
        />
      )}
      {status.paused && !status.needs_reauth && (
        <Banner text="Syncing is paused because the cache was cleared." action={<Button onClick={() => void syncNow()}>Sync now</Button>} />
      )}
      {status.sync.last_error && !status.needs_reauth && (
        <Banner text={`The last sync didn't finish: ${status.sync.last_error}`} />
      )}
      {error && <Banner text={error} />}

      {openThread ? (
        <ThreadReader threadId={openThread} me={status.email ?? ""} onBack={() => setOpenThread(null)} />
      ) : messages.length === 0 ? (
        loading ? (
          <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>
        ) : (
          <EmptyState
            icon={<Inbox />}
            title={debounced ? "Nothing matches that search" : status.messages === 0 ? "No mail cached yet" : "Nothing here"}
            body={
              debounced
                ? `Only the last ${status.retention_days} days are on this computer.`
                : status.messages === 0
                  ? "The first sync can take a few minutes on a big mailbox."
                  : undefined
            }
          />
        )
      ) : (
        <>
          <ListGroup>
            {messages.map((m) => (
              <ListRow
                key={m.thread_id}
                icon={<Avatar name={m.from_name || m.from_addr} />}
                title={
                  <span className="flex items-center gap-1.5">
                    <span className="truncate">
                      {folder === "sent" ? `To ${m.to.join(", ") || "(no one)"}` : m.from_name || m.from_addr}
                    </span>
                    {m.thread_count > 1 && <span className="font-normal text-ink-faint">{m.thread_count}</span>}
                  </span>
                }
                meta={
                  <>
                    <span className="text-ink">{m.subject || "(no subject)"}</span>
                    {m.snippet && <span> · {m.snippet}</span>}
                  </>
                }
                muted={!m.unread}
                trailing={
                  <>
                    {m.unread && <Badge tone="info">Unread</Badge>}
                    <span>{shortDate(m.date_ms)}</span>
                  </>
                }
                onClick={() => setOpenThread(m.thread_id)}
              />
            ))}
          </ListGroup>
          {hasMore && (
            <div className="mt-3 flex justify-center">
              <Button onClick={() => void load(true, messages[messages.length - 1]?.date_ms)} disabled={loading}>
                {loading ? "Loading…" : "Load more"}
              </Button>
            </div>
          )}
        </>
      )}
      {confirmDialog}
    </PageShell>
  );
}

function Banner({ text, action }: { text: string; action?: React.ReactNode }) {
  return (
    <div className="mb-3 flex items-center gap-3 rounded-xl border border-warning/30 bg-warning/10 px-3.5 py-2.5 text-[12.5px] text-ink">
      <AlertTriangle className="h-4 w-4 shrink-0 text-warning" />
      <span className="min-w-0 flex-1">{text}</span>
      {action}
    </div>
  );
}

function ThreadReader({ threadId, me, onBack }: { threadId: string; me: string; onBack: () => void }) {
  const [messages, setMessages] = useState<MailMessage[] | null>(null);
  const [draft, setDraft] = useState<{ item_id: string; body: string } | null>(null);
  const [canSend, setCanSend] = useState(false);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());

  const load = useCallback(async () => {
    try {
      const res = await api.mailThread(threadId);
      setMessages(res.messages);
      setDraft(res.draft);
      setCanSend(res.can_send);
      const last = res.messages[res.messages.length - 1];
      if (last) setExpanded((prev) => (prev.size ? prev : new Set([last.id])));
    } catch {
      setMessages([]);
    }
  }, [threadId]);

  useEffect(() => {
    void load();
  }, [load]);

  if (!messages) return <div className="py-10 text-center text-[12.5px] text-ink-faint">Loading…</div>;

  const subject = messages[messages.length - 1]?.subject || messages[0]?.subject || "(no subject)";
  const mine = (addr: string) => !!me && addr.toLowerCase() === me.toLowerCase();
  // Only someone else's message can be answered; a thread of the user's own sent mail gets no reply box.
  const replyTo = [...messages].reverse().find((m) => !mine(m.from_addr))?.from_addr ?? "";

  return (
    <div>
      <div className="mb-3 flex items-start gap-2">
        <button
          type="button"
          onClick={onBack}
          className="press ring-focus mt-0.5 inline-flex h-7 items-center gap-1 rounded-md px-1.5 text-[12.5px] text-ink-muted hover:bg-state-hover hover:text-ink"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back
        </button>
        <h2 className="min-w-0 flex-1 text-[16px] font-semibold leading-snug text-ink">{subject}</h2>
        <Button
          icon={<Mail />}
          onClick={() =>
            void openExternal(
              `https://mail.google.com/mail/u/?authuser=${encodeURIComponent(me)}#all/${encodeURIComponent(threadId)}`,
            )
          }
        >
          Open in Gmail
        </Button>
      </div>
      {messages.length === 0 ? (
        <EmptyState compact icon={<Mail />} title="This thread isn't cached any more" body="It may be older than the cache keeps, or it was deleted in Gmail." />
      ) : (
        <div className="divide-y divide-line rounded-2xl border border-line bg-paper-raised">
          {messages.map((m) => {
            const open = expanded.has(m.id);
            return (
              <div key={m.id} className="px-4 py-3">
                <button
                  type="button"
                  className="ring-focus flex w-full items-start gap-3 rounded-lg text-left"
                  onClick={() =>
                    setExpanded((prev) => {
                      const next = new Set(prev);
                      if (next.has(m.id)) next.delete(m.id);
                      else next.add(m.id);
                      return next;
                    })
                  }
                  aria-expanded={open}
                >
                  <Avatar name={m.from_name || m.from_addr} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-baseline justify-between gap-3">
                      <span className="truncate text-[13px] font-semibold text-ink">
                        {m.from_name || m.from_addr}
                        {m.from_name && <span className="ml-1.5 font-normal text-ink-faint">{m.from_addr}</span>}
                      </span>
                      <span className="shrink-0 text-[11.5px] text-ink-faint">{longDate(m.date_ms)}</span>
                    </div>
                    {open ? (
                      <div className="truncate text-[12px] text-ink-muted">
                        To {m.to.join(", ") || "(no one)"}
                        {m.cc.length > 0 && ` · Cc ${m.cc.join(", ")}`}
                      </div>
                    ) : (
                      <div className="truncate text-[12px] text-ink-muted">{m.snippet}</div>
                    )}
                  </div>
                </button>
                {open && (
                  <div className="mt-3 whitespace-pre-wrap break-words pl-11 text-[13px] leading-relaxed text-ink">
                    {m.body.trim() || m.snippet}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
      {replyTo && (
        <div className="mt-4">
          <DraftReply threadId={threadId} draft={draft} to={replyTo} canSend={canSend} onChanged={() => void load()} />
        </div>
      )}
    </div>
  );
}
