// Pure helpers for the group chat thread: bubbles, dividers, member colours, @mentions.
import type { CrewMember } from "../../lib/api";
import { contrast, hexToRgb, isHex, readableText } from "../../lib/themes/custom";

type Rgb = [number, number, number];

/** Messages further apart than this start a new cluster, under a time divider. */
export const CLUSTER_GAP_MS = 15 * 60 * 1000;

const LIST_ITEM = /^\s*([-*+•]|\d+[.)])\s/;
const FENCE = /^\s*(```|~~~)/;
const INDENTED = /^(\t| {2,})\S/;

/**
 * A reply as separate short bubbles, split at blank lines. Whatever markdown holds together stays together:
 * fenced and indented code, $$ maths, <details>, a list with its indented continuations, a list or table with
 * the sentence that introduces it. Render only: the stored message is untouched.
 */
export function splitBubbles(text: string): string[] {
  const lines = text.replace(/\r\n?/g, "\n").replace(/^\n+/, "").trimEnd().split("\n");
  const chunks: string[] = [];
  let cur: string[] = [];
  let fence = false;
  let math = false;
  let details = 0;
  const flush = () => {
    const t = cur.join("\n").replace(/^\n+/, "").trimEnd();
    if (t.trim()) chunks.push(t);
    cur = [];
  };
  const lastFilled = () => [...cur].reverse().find((l) => l.trim() !== "");
  lines.forEach((line, i) => {
    if (FENCE.test(line)) fence = !fence;
    else if (!fence) {
      if ((line.match(/\$\$/g) ?? []).length % 2 === 1) math = !math;
      details += (line.match(/<details[\s>]/gi) ?? []).length - (line.match(/<\/details>/gi) ?? []).length;
    }
    if (line.trim() !== "" || fence || math || details > 0) {
      cur.push(line);
      return;
    }
    // A blank line: a break between bubbles unless the next line carries on the same block.
    const next = lines.slice(i + 1).find((l) => l.trim() !== "");
    const prev = lastFilled();
    const inList = prev !== undefined && (LIST_ITEM.test(prev) || INDENTED.test(prev));
    if (next !== undefined && (INDENTED.test(next) || (inList && LIST_ITEM.test(next)))) cur.push(line);
    else flush();
  });
  flush();
  const out: string[] = [];
  for (const chunk of chunks) {
    const prev = out[out.length - 1];
    const joins = (LIST_ITEM.test(chunk) || chunk.startsWith("|") || chunk.startsWith(">") || chunk.startsWith("$$") || FENCE.test(chunk)) && prev !== undefined;
    const prevIsList = prev !== undefined && (LIST_ITEM.test(prev.split("\n").slice(-1)[0]) || prev.trimEnd().endsWith(":") || prev.startsWith("|") || prev.startsWith(">"));
    if (joins && prevIsList) out[out.length - 1] = `${prev}\n\n${chunk}`;
    // A heading belongs to what follows it.
    else if (prev !== undefined && /^#{1,6}\s/.test(prev) && !prev.includes("\n")) out[out.length - 1] = `${prev}\n\n${chunk}`;
    else out.push(chunk);
  }
  return out.length ? out : [""];
}

const time = (d: Date) => d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** "Today 3:42 PM", "Yesterday 9:10 AM", "Mon 3:42 PM", "Dec 3, 3:42 PM". */
export function dividerLabel(ts: number, now: number = Date.now()): string {
  const d = new Date(ts);
  const days = Math.round((startOfDay(new Date(now)) - startOfDay(d)) / 86_400_000);
  if (days <= 0) return `Today ${time(d)}`;
  if (days === 1) return `Yesterday ${time(d)}`;
  if (days < 7) return `${d.toLocaleDateString(undefined, { weekday: "short" })} ${time(d)}`;
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  return `${d.toLocaleDateString(undefined, sameYear ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" })}, ${time(d)}`;
}

/** Whether a time divider goes above a message: the first one, a long quiet gap before it, or a new calendar day. */
export function needsDivider(prevTs: number | null, ts: number): boolean {
  return prevTs === null || ts - prevTs >= CLUSTER_GAP_MS || startOfDay(new Date(prevTs)) !== startOfDay(new Date(ts));
}

const channels = (v: string): Rgb => {
  const [r = 0, g = 0, b = 0] = v.trim().split(/\s+/).map(Number);
  return [r, g, b];
};

/**
 * A member's colour as text on the page: their own hue, nudged toward the ink until it reads at 4.5:1.
 * `paper` is the page colour as "r g b" (the `--paper` token).
 */
export function memberInk(color: string | undefined, paper: string): string {
  const base = color && isHex(color) ? hexToRgb(color) : ([110, 106, 96] as Rgb);
  const [r, g, b] = readableText(channels(paper), base);
  return `rgb(${r} ${g} ${b})`;
}

/** The contrast the name colour reaches on the page, for tests. */
export function memberInkContrast(color: string, paper: string): number {
  const [r, g, b] = readableText(channels(paper), hexToRgb(color));
  return contrast(channels(paper), [r, g, b]);
}

export interface Mentionable { id: string; name: string }
export type MentionPart<T extends Mentionable = Mentionable> = { text: string } | { member: T; text: string };

const firstWord = (name: string) => name.trim().split(/\s+/)[0] ?? "";
const isWordChar = (c: string | undefined) => !!c && /[\p{L}\p{N}_-]/u.test(c);

/** What to type after "@" for this member: their first name, or the full name when two share it. */
export function mentionName(member: Mentionable, all: Mentionable[]): string {
  const first = firstWord(member.name);
  return all.some((m) => m.id !== member.id && firstWord(m.name).toLowerCase() === first.toLowerCase()) ? member.name.trim() : first;
}

/** Which member an "@name" at the start of `rest` means: the full name, else the first word, as the backend reads it. */
function memberAt<T extends Mentionable>(rest: string, members: T[]): { member: T; len: number } | null {
  const lower = rest.toLowerCase();
  for (const m of members) {
    const full = m.name.trim();
    if (full.includes(" ") && lower.startsWith(full.toLowerCase()) && !isWordChar(rest[full.length])) return { member: m, len: full.length };
  }
  let n = 0;
  while (isWordChar(rest[n])) n++;
  if (!n) return null;
  const word = lower.slice(0, n);
  const m = members.find((x) => firstWord(x.name).toLowerCase() === word);
  return m ? { member: m, len: n } : null;
}

/** A sent message as text and mention chips: "@Pip what do you think?" starts with Pip's chip. */
export function parseMentions<T extends Mentionable>(text: string, members: T[]): MentionPart<T>[] {
  const parts: MentionPart<T>[] = [];
  let last = 0;
  for (let i = 0; i < text.length; i++) {
    if (text[i] !== "@" || (i > 0 && isWordChar(text[i - 1]))) continue;
    const hit = memberAt(text.slice(i + 1), members);
    if (!hit) continue;
    if (i > last) parts.push({ text: text.slice(last, i) });
    parts.push({ member: hit.member, text: text.slice(i, i + 1 + hit.len) });
    last = i + 1 + hit.len;
    i = last - 1;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}

/** The "@partial" right before the caret, if the caret is in one: where it starts and what was typed after "@". */
export function findMention(value: string, caret: number): { start: number; query: string } | null {
  const m = /(^|\s)@([\p{L}\p{N}_-]*)$/u.exec(value.slice(0, caret));
  return m ? { start: caret - m[2].length - 1, query: m[2] } : null;
}

/** Members that fit what was typed after "@": a name (or any word of it) starting with it; the first name first. */
export function filterMembers<T extends Mentionable>(members: T[], query: string): T[] {
  const q = query.toLowerCase();
  if (!q) return members;
  const words = (m: T) => m.name.toLowerCase().split(/\s+/);
  const first = members.filter((m) => words(m)[0].startsWith(q));
  const rest = members.filter((m) => !first.includes(m) && words(m).some((w) => w.startsWith(q)));
  return [...first, ...rest];
}

/** Where a message sits in the thread, so its bubbles know their neighbours. */
export interface GroupSlot {
  /** "me" bubbles sit on the right; members on the left. */
  side: "me" | "them";
  /** The speaker, for a member's message (undefined when they have since left the crew). */
  member?: CrewMember;
  /** The group's members, for @mention chips. */
  members: CrewMember[];
  /** First and last message of a cluster of the same speaker. */
  first: boolean;
  last: boolean;
  /** Arrived while the thread was open: it settles in once. */
  arrive: boolean;
  /** The page and ink colours as "r g b", so names and chips can be made to read. */
  paper: string;
  ink: string;
}

/** A message as one quiet line of plain words: markdown marks removed. For the sidebar preview. */
export function plainPreview(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s{0,3}(#{1,6}|>|[-*+•]|\d+[.)])\s+/gm, "")
    .replace(/(\*\*|__|~~|[*_`])/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** Speakers from a shared chat start with this: "room:Kim", or "room:Bo (Kim's crew)" for someone else's crew. */
export const ROOM_PREFIX = "room:";

/** Someone else in a shared chat, shaped like a crew member so the thread draws them the same way. */
export interface RoomMember extends CrewMember {
  /** A person (initials) rather than a crew member (a bot avatar). */
  person: boolean;
}

/** The member for a "room:…" speaker: the label as the name and a steady colour from the crew palette. */
export function roomMember(speaker: string): RoomMember {
  const name = speaker.slice(ROOM_PREFIX.length).trim() || "Someone";
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
  return {
    id: speaker,
    name,
    person: !/'s crew\)$/.test(name),
    avatar: "",
    color: ROOM_COLORS[h % ROOM_COLORS.length],
    instructions: "",
    apps: [],
    created_at: 0,
    updated_at: 0,
  };
}

/** The crew palette (CrewEditor's CREW_COLORS); repeated so this file stays free of components. */
const ROOM_COLORS = ["#d97757", "#52796f", "#6d597a", "#3a6ea5", "#b5651d", "#a44a3f", "#2a9d8f", "#c9a227"];

/** Everyone from other computers who has written in this chat, in order of first message. */
export function roomMembers(messages: { speaker?: string }[]): RoomMember[] {
  const seen = new Map<string, RoomMember>();
  for (const m of messages) if (m.speaker?.startsWith(ROOM_PREFIX) && !seen.has(m.speaker)) seen.set(m.speaker, roomMember(m.speaker));
  return [...seen.values()];
}

/** "Kim Lee" → "KL", "Bo (Kim's crew)" → "B". */
export function initials(name: string): string {
  const words = name.replace(/\(.*\)/, "").trim().split(/\s+/).filter(Boolean);
  return (words.length > 1 ? words[0][0] + words[words.length - 1][0] : words[0]?.[0] ?? "?").toUpperCase();
}
