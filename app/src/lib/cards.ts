// Action cards: a button the agent puts under its reply for a step only the
// person can take (THE-83). The agent's `show_card` tool makes one; the
// backend sends it as a `card` event and saves it on the reply, so it comes
// back with the chat. Kinds:
//
//   connect   connect an app zWork doesn't have yet (Composio)
//   settings  open a page of Settings, or the Connectors page
//
// A press goes back to the backend as a structured answer (card id + choice),
// never as text the agent could also read in a page. Picking between options
// and approving a risky step have their own cards in the composer.
//
// Pure helpers only (no store, no Tauri), so they unit-test in node.
import type { MessagePart } from "./store";

export type CardAnswer = "connected" | "dismissed" | "opened";

interface CardBase {
  id: string;
  /** zWork's own name for the app or page, e.g. "Gmail" or "Models". */
  name: string;
  answer?: CardAnswer;
}
export interface ConnectCard extends CardBase {
  kind: "connect";
  /** Composio slug, e.g. "gmail" or "googlecalendar". */
  app: string;
}
export interface SettingsCard extends CardBase {
  kind: "settings";
  /** A Settings section, or "connectors" for the Connectors page. */
  section: string;
}
export type ActionCardData = ConnectCard | SettingsCard;

type ToolPart = Extract<MessagePart, { kind: "tool" }>;

const SLUG = /^[a-z0-9_]{1,60}$/;
const ANSWERS: CardAnswer[] = ["connected", "dismissed", "opened"];
/** Settings sections a card may open (mirrors `cards.rs` PAGES). */
const SECTIONS = ["models", "general", "memory", "account", "appearance", "integrations", "connectors"];

/** A card from the wire or a saved reply, or undefined if it isn't one. */
export function parseCard(raw: unknown): ActionCardData | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const r = raw as Record<string, unknown>;
  if (typeof r.id !== "string" || !r.id.startsWith("card_") || typeof r.name !== "string") return undefined;
  const answer = ANSWERS.includes(r.answer as CardAnswer) ? (r.answer as CardAnswer) : undefined;
  const name = r.name.slice(0, 60);
  if (r.kind === "connect" && typeof r.app === "string" && SLUG.test(r.app)) {
    return { id: r.id, kind: "connect", app: r.app, name, answer };
  }
  if (r.kind === "settings" && typeof r.section === "string" && SECTIONS.includes(r.section)) {
    return { id: r.id, kind: "settings", section: r.section, name, answer };
  }
  return undefined;
}

/** Put a card on the tool part that made it (matched by the model's tool-call id). */
export function attachCard(parts: MessagePart[], toolUseId: string, card: ActionCardData): MessagePart[] {
  let found = false;
  const next = parts.map((p) => {
    if (p.kind !== "tool" || p.id !== toolUseId) return p;
    found = true;
    return { ...p, card, done: true };
  });
  if (found) return next;
  // The card arrived before its tool part (or without one): it still shows.
  return [...parts, { kind: "tool", id: toolUseId, tool: "show_card", label: card.name, done: true, card }];
}

/** Record a press on the card with this id, wherever it sits in the reply. */
export function answerCard(parts: MessagePart[], cardId: string, answer: CardAnswer): MessagePart[] {
  return parts.map((p) => (p.kind === "tool" && p.card && p.card.id === cardId ? { ...p, card: { ...p.card, answer } } : p));
}

/** The reply's cards, in order. */
export function cardsIn(parts: MessagePart[]): (ToolPart & { card: ActionCardData })[] {
  return parts.filter((p): p is ToolPart & { card: ActionCardData } => p.kind === "tool" && !!p.card);
}

/** True for the tool part behind a card: it is the card, not a step to list. */
export function isCardPart(p: MessagePart): boolean {
  return p.kind === "tool" && (p.tool === "show_card" || !!p.card);
}

/** What the chat shows as the person's message after a finished connect. */
export function continuationText(card: ConnectCard): string {
  return `Connected ${card.name}.`;
}

export function appLogoUrl(app: string): string {
  return `https://logos.composio.dev/api/${encodeURIComponent(app)}`;
}

/**
 * Wait for the sign-in that a Connect press opened to finish: polls the
 * connected accounts until the app is active. Resolves true once it is,
 * false after `attempts` tries (about two minutes by default).
 */
export async function waitForConnection(
  app: string,
  fetchAccounts: () => Promise<{ app: string; status: string }[]>,
  opts: { intervalMs?: number; attempts?: number; sleep?: (ms: number) => Promise<void> } = {},
): Promise<boolean> {
  const { intervalMs = 3000, attempts = 40 } = opts;
  const sleep = opts.sleep ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  for (let i = 0; i < attempts; i++) {
    try {
      const accounts = await fetchAccounts();
      if (accounts.some((a) => a.app === app && a.status === "ACTIVE")) return true;
    } catch {
      // A failed check isn't an answer; try again.
    }
    if (i < attempts - 1) await sleep(intervalMs);
  }
  return false;
}

/** A connect failure in words a person can act on, not a status line and JSON. */
export function friendlyConnectError(raw: string): string {
  if (raw.includes("composio_auth_config_not_found") || raw.includes("not yet configured")) {
    return "This app isn't ready to connect yet. Please try again later.";
  }
  if (/sign in|401|access_denied/i.test(raw)) return "Sign in to zWork first, then connect your apps.";
  if (/composio_unreachable|Failed to fetch|NetworkError|Failed to reach/i.test(raw)) {
    return "Couldn't reach zWork. Check your internet connection and try again.";
  }
  const inner = raw.match(/"error"\s*:\s*"([^"]+)"/)?.[1];
  return inner && !inner.includes("_") ? inner : "Something went wrong connecting this app. Please try again.";
}
