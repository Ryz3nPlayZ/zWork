// Action cards (THE-83): reading a card off the wire or a saved reply, putting
// it on the reply, recording a press, and waiting for a connect to finish.
import { describe, expect, it } from "vitest";
import type { MessagePart } from "./store";
import {
  answerCard,
  attachCard,
  cardsIn,
  continuationText,
  friendlyConnectError,
  isCardPart,
  parseCard,
  waitForConnection,
  type ConnectCard,
} from "./cards";

const gmail = { id: "card_1", kind: "connect", app: "gmail", name: "Gmail" };
const models = { id: "card_2", kind: "settings", page: "models", section: "models", name: "Models" };

describe("parseCard", () => {
  it("reads the two kinds the agent can show", () => {
    expect(parseCard(gmail)).toEqual({ ...gmail, answer: undefined });
    expect(parseCard({ ...models, answer: "opened" })).toMatchObject({ kind: "settings", section: "models", answer: "opened" });
  });

  it("drops anything that isn't a card zWork made", () => {
    expect(parseCard(null)).toBeUndefined();
    expect(parseCard({ ...gmail, id: "x1" })).toBeUndefined();
    expect(parseCard({ ...gmail, kind: "pay" })).toBeUndefined();
    // An app slug is all zWork needs; anything shaped like a URL or markup is refused.
    expect(parseCard({ ...gmail, app: "https://evil.example" })).toBeUndefined();
    expect(parseCard({ ...models, section: "billing" })).toBeUndefined();
    expect(parseCard({ ...gmail, answer: "approved" })?.answer).toBeUndefined();
  });
});

describe("cards in a reply", () => {
  const reply: MessagePart[] = [
    { kind: "text", text: "I need Gmail to read your inbox." },
    { kind: "tool", id: "call_1", tool: "show_card", label: "Running show_card", done: false },
  ];

  it("attaches the card to the call that made it, and keeps the answer text", () => {
    const parts = attachCard(reply, "call_1", parseCard(gmail)!);
    expect(parts).toHaveLength(2);
    expect(parts[0]).toEqual(reply[0]);
    expect(cardsIn(parts).map((p) => p.card.id)).toEqual(["card_1"]);
    expect(isCardPart(parts[1])).toBe(true);
  });

  it("still shows a card whose call it never saw", () => {
    const parts = attachCard([reply[0]], "call_9", parseCard(gmail)!);
    expect(cardsIn(parts)).toHaveLength(1);
  });

  it("records a press on the right card only", () => {
    let parts = attachCard(reply, "call_1", parseCard(gmail)!);
    parts = attachCard(parts, "call_2", parseCard(models)!);
    parts = answerCard(parts, "card_1", "connected");
    expect(cardsIn(parts).map((p) => p.card.answer)).toEqual(["connected", undefined]);
  });

  it("a normal step is not a card", () => {
    expect(isCardPart({ kind: "tool", id: "t", tool: "bash", label: "Ran", done: true })).toBe(false);
    expect(isCardPart({ kind: "text", text: "hi" })).toBe(false);
  });

  it("the message after a connect names the app", () => {
    expect(continuationText(parseCard(gmail) as ConnectCard)).toBe("Connected Gmail.");
  });
});

describe("waitForConnection", () => {
  const noWait = { intervalMs: 0, sleep: async () => {} };

  it("resolves once the app's account is active", async () => {
    let calls = 0;
    const fetchAccounts = async () => {
      calls++;
      if (calls === 1) throw new Error("offline for a moment");
      return calls < 3 ? [{ app: "gmail", status: "INITIATED" }] : [{ app: "gmail", status: "ACTIVE" }];
    };
    expect(await waitForConnection("gmail", fetchAccounts, noWait)).toBe(true);
    expect(calls).toBe(3);
  });

  it("gives up after its tries, and another app's account doesn't count", async () => {
    const fetchAccounts = async () => [{ app: "slack", status: "ACTIVE" }];
    expect(await waitForConnection("gmail", fetchAccounts, { ...noWait, attempts: 3 })).toBe(false);
  });
});

describe("friendlyConnectError", () => {
  it("says what to do, never a status line or JSON", () => {
    expect(friendlyConnectError("Sign in to zWork Cloud to connect integrations.")).toMatch(/^Sign in to zWork first/);
    expect(friendlyConnectError("TypeError: Failed to fetch")).toMatch(/internet connection/);
    expect(friendlyConnectError('500: {"error":"composio_internal_error"}')).toMatch(/Something went wrong/);
  });
});
