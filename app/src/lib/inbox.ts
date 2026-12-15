import type { InboxItem } from "./api";

/** One message in the feed: an item, plus any identical copies posted after it. */
export interface InboxEntry {
  item: InboxItem;
  /** Every id this entry stands for, newest first (one unless it repeated). */
  ids: string[];
  /** Any copy still unread. */
  unread: boolean;
  /** The copies still unread, so reading the entry reads all of them. */
  unreadIds: string[];
}

/**
 * Models write lists with "•", one per line or all on one line. Markdown reads
 * either as a single paragraph, so the bullets ran together; make them a list.
 */
export function normalizeBody(body: string): string {
  return body
    .split("\n")
    .flatMap((line) => {
      const parts = line.split(/\s+[•◦▪]\s+/);
      const head = parts[0].replace(/^\s*[•◦▪]\s*/, "- ");
      if (parts.length === 1) return [head];
      // "Summary: • a • b" keeps its lead-in as its own line above the list.
      const lead = /^\s*[•◦▪]/.test(parts[0]) ? [head] : [parts[0], ""];
      return [...lead, ...parts.slice(1).map((p) => `- ${p}`)];
    })
    .join("\n");
}

const OK_PREFIX = /^Needs your OK:\s*/;

/**
 * A step zWork held back for the user's yes. Connector actions carry the
 * action itself (Approve runs it); other skipped steps are a notice whose
 * title names the step, and the user can have zWork do it in the chat.
 */
export function asksOk(item: InboxItem): boolean {
  return !!item.pending_action || (item.kind === "flag" && OK_PREFIX.test(item.title));
}

/** The step itself, without the "Needs your OK:" label the section already shows. */
export function stepOf(item: InboxItem): string {
  const bold = /\*\*([^*]+)\*\*/.exec(item.body)?.[1];
  return item.pending_action ? item.title : (bold ?? item.title.replace(OK_PREFIX, ""));
}

/** What's left of a skipped step's body once the step and the boilerplate are gone (an email sender warning, say). */
export function okNote(item: InboxItem): string {
  return item.body
    .split("\n")
    .filter((l) => !/^(A scheduled job (skipped|stopped)|\*\*.*\*\*$|Open the conversation and ask zWork)/.test(l.trim()))
    .join("\n")
    .trim();
}

/** Unread messages as the Inbox shows them: 300 copies of one notice count once. */
export function unreadMessages(items: InboxItem[]): number {
  return collapseRepeats(items.filter((i) => !i.read)).length;
}

/** Copies posted again and again become one entry, shown as the newest. */
export function collapseRepeats(items: InboxItem[]): InboxEntry[] {
  const byKey = new Map<string, InboxEntry>();
  const out: InboxEntry[] = [];
  for (const item of items) {
    // Something waiting for an OK is a separate decision each time. A job's
    // notices about itself ("ran late", "hit an error") repeat with only the
    // date changed, so those match on the title alone; results need the text.
    const notice = item.kind === "flag" || item.kind === "error";
    const key = item.pending_action
      ? item.id
      : [item.task_id ?? "", item.kind, item.title, notice ? "" : item.body].join("\u0000");
    const seen = byKey.get(key);
    if (seen) {
      seen.ids.push(item.id);
      if (!item.read) seen.unreadIds.push(item.id);
      seen.unread ||= !item.read;
      continue;
    }
    const entry = { item, ids: [item.id], unread: !item.read, unreadIds: item.read ? [] : [item.id] };
    byKey.set(key, entry);
    out.push(entry);
  }
  return out;
}

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export function isToday(ms: number, now: number): boolean {
  return startOfDay(ms) >= startOfDay(now);
}

/** The clock for today, a weekday this week, a date before that. */
export function shortTime(ms: number, now: number): string {
  const d = new Date(ms);
  if (isToday(ms, now)) return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (startOfDay(now) - startOfDay(ms) < 6 * 86_400_000) return d.toLocaleDateString([], { weekday: "long" });
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
}

/** Long enough that it opens clamped with "Show more". */
export function isLong(body: string): boolean {
  return body.length > 420 || body.split("\n").filter((l) => l.trim()).length > 6;
}
