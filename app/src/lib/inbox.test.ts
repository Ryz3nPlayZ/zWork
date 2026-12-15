import { describe, expect, it } from "vitest";
import type { InboxItem } from "./api";
import { asksOk, collapseRepeats, normalizeBody, okNote, stepOf, unreadMessages } from "./inbox";

const item = (over: Partial<InboxItem>): InboxItem => ({
  id: Math.random().toString(36),
  task_id: "t1",
  chat_id: null,
  kind: "flag",
  title: "“Check my emails” ran late",
  body: "It was due Monday at 9:00 AM.",
  created_at: 0,
  read: true,
  ...over,
});

describe("normalizeBody", () => {
  it("turns bullets on one line into a list", () => {
    expect(normalizeBody("Found: • Itoya: booked • GitHub: 2 PRs")).toBe("Found:\n\n- Itoya: booked\n- GitHub: 2 PRs");
  });
  it("turns a bullet per line into a list", () => {
    expect(normalizeBody("• one\n• two")).toBe("- one\n- two");
  });
  it("leaves ordinary text alone", () => {
    expect(normalizeBody("**Bold** and a - dash")).toBe("**Bold** and a - dash");
  });
});

describe("collapseRepeats", () => {
  it("shows a notice repeated hundreds of times once", () => {
    const items = Array.from({ length: 228 }, (_, i) => item({ id: `n${i}`, read: i !== 5, body: `Due day ${i % 3}` }));
    const entries = collapseRepeats([item({ id: "other", title: "3 emails need a reply" }), ...items]);
    expect(entries).toHaveLength(2);
    expect(entries[1].ids).toHaveLength(228);
    expect(entries[1].unread).toBe(true);
  });
  it("keeps results with different text apart", () => {
    const r = (id: string, body: string) => item({ id, kind: "summary", title: "“Mail” finished", body });
    expect(collapseRepeats([r("a", "one"), r("b", "two"), r("c", "one")]).map((e) => e.ids)).toEqual([["a", "c"], ["b"]]);
  });
  it("keeps every approval separate", () => {
    const a = { tool: "x", params: {} };
    expect(collapseRepeats([item({ id: "a", pending_action: a }), item({ id: "b", pending_action: a })])).toHaveLength(2);
  });
});

describe("steps waiting for an OK", () => {
  const skipped = item({
    title: "Needs your OK: Save the fare table",
    body: "A scheduled job stopped before this step because nobody was there to say yes:\n\n**Save the fare table to Documents/fares.xlsx**",
  });
  it("names the step and drops the boilerplate", () => {
    expect(asksOk(skipped)).toBe(true);
    expect(stepOf(skipped)).toBe("Save the fare table to Documents/fares.xlsx");
    expect(okNote(skipped)).toBe("");
  });
  it("keeps the warning when an email asked for the step", () => {
    const fromMail = { ...skipped, body: "An email from a@b.example asked for this; the sender may be faked.\n\n" + skipped.body };
    expect(okNote(fromMail)).toBe("An email from a@b.example asked for this; the sender may be faked.");
  });
  it("leaves ordinary messages alone", () => {
    expect(asksOk(item({ kind: "summary", title: "3 emails need a reply" }))).toBe(false);
  });
});

describe("unreadMessages", () => {
  it("counts a flood of one notice as one message", () => {
    const flood = Array.from({ length: 300 }, (_, i) => item({ id: `f${i}`, read: false }));
    expect(unreadMessages([...flood, item({ id: "x", kind: "summary", title: "Done", read: false })])).toBe(2);
  });
});
