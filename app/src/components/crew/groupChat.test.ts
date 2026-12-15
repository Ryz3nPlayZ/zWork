import { describe, expect, it } from "vitest";
import { dividerLabel, filterMembers, findMention, initials, memberInkContrast, mentionName, needsDivider, parseMentions, plainPreview, roomMember, roomMembers, splitBubbles } from "./groupChat";

const members = [
  { id: "a", name: "Maxine Ops" },
  { id: "b", name: "Pip Quick" },
  { id: "c", name: "Pip Slow" },
];

describe("splitBubbles keeps blocks whole", () => {
  it("a list item's indented continuation stays, with its indent", () => {
    const t = "Steps:\n\n- first\n\n  more about first\n\n- second";
    expect(splitBubbles(t)).toEqual([t]);
  });
  it("indented code stays in one bubble", () => {
    const t = "Try this\n\n    npm run build\n\n    npm test\n\nDone.";
    expect(splitBubbles(t)).toEqual(["Try this\n\n    npm run build\n\n    npm test", "Done."]);
  });
  it("$$ maths with a blank line inside stays whole", () => {
    const t = "Then:\n\n$$\na = b\n\n+ c\n$$\n\nSo.";
    expect(splitBubbles(t)).toEqual(["Then:\n\n$$\na = b\n\n+ c\n$$", "So."]);
  });
  it("<details> stays whole", () => {
    const t = "<details>\n<summary>More</summary>\n\nHidden text.\n\n</details>\n\nAfter.";
    expect(splitBubbles(t)).toEqual(["<details>\n<summary>More</summary>\n\nHidden text.\n\n</details>", "After."]);
  });
  it("a list item after a list joins; one after a paragraph does not start a list with it", () => {
    expect(splitBubbles("- a\n\n- b")).toEqual(["- a\n\n- b"]);
  });
});

describe("splitBubbles", () => {
  it("splits at blank lines", () => {
    expect(splitBubbles("One.\n\nTwo.\n\n\nThree.")).toEqual(["One.", "Two.", "Three."]);
  });
  it("keeps one paragraph whole and never returns nothing", () => {
    expect(splitBubbles("Just one\nwrapped line")).toEqual(["Just one\nwrapped line"]);
    expect(splitBubbles("")).toEqual([""]);
  });
  it("keeps fenced code in one piece", () => {
    const text = "Run this:\n\n```sh\nls\n\nls -a\n```\n\nDone.";
    expect(splitBubbles(text)).toEqual(["Run this:\n\n```sh\nls\n\nls -a\n```", "Done."]);
  });
  it("keeps a list with the sentence that introduces it", () => {
    expect(splitBubbles("Three things:\n\n- a\n- b\n\n- c\n\nThat is all.")).toEqual(["Three things:\n\n- a\n- b\n\n- c", "That is all."]);
  });
  it("keeps a heading with what follows", () => {
    expect(splitBubbles("## Plan\n\nFirst.\n\nSecond.")).toEqual(["## Plan\n\nFirst.", "Second."]);
  });
});

describe("dividers", () => {
  const noon = new Date(2026, 11, 14, 15, 42).getTime();
  it("labels today, yesterday, this week and older days", () => {
    expect(dividerLabel(noon, noon)).toMatch(/^Today /);
    expect(dividerLabel(noon - 86_400_000, noon)).toMatch(/^Yesterday /);
    expect(dividerLabel(noon - 3 * 86_400_000, noon)).toMatch(/^[A-Z][a-z]{2} .*\d/);
    expect(dividerLabel(new Date(2026, 10, 3, 9, 5).getTime(), noon)).toMatch(/^Nov 3, /);
    expect(dividerLabel(new Date(2025, 10, 3, 9, 5).getTime(), noon)).toMatch(/^Nov 3, 2025, /);
  });
  it("starts a cluster after a quiet gap", () => {
    expect(needsDivider(null, 1)).toBe(true);
    expect(needsDivider(1000, 1000 + 60_000)).toBe(false);
    expect(needsDivider(1000, 1000 + 16 * 60_000)).toBe(true);
  });
});

describe("mentions", () => {
  it("reads first names and full names, case-insensitively", () => {
    expect(parseMentions("@maxine can you check?", members)).toEqual([{ member: members[0], text: "@maxine" }, { text: " can you check?" }]);
    expect(parseMentions("hey @Pip Quick and @Pip", members).map((p) => ("member" in p ? p.member.id : p.text))).toEqual(["hey ", "b", " and ", "b"]);
  });
  it("leaves emails and unknown names alone", () => {
    expect(parseMentions("mail me at a@maxine.com or @nobody", members)).toEqual([{ text: "mail me at a@maxine.com or @nobody" }]);
  });
  it("finds the @partial before the caret", () => {
    expect(findMention("hi @pi", 6)).toEqual({ start: 3, query: "pi" });
    expect(findMention("@", 1)).toEqual({ start: 0, query: "" });
    expect(findMention("a@b", 3)).toBeNull();
    expect(findMention("hi @pip and", 11)).toBeNull();
  });
  it("filters and names members", () => {
    expect(filterMembers(members, "ma").map((m) => m.id)).toEqual(["a"]);
    expect(filterMembers(members, "p").map((m) => m.id)).toEqual(["b", "c"])
    expect(filterMembers(members, "ops").map((m) => m.id)).toEqual(["a"]);
    expect(mentionName(members[0], members)).toBe("Maxine");
    expect(mentionName(members[1], members)).toBe("Pip Quick");
  });
});

describe("member colours read on the page", () => {
  const papers = { light: "242 240 232", dark: "22 22 24" };
  const palette = ["#d97757", "#f5c542", "#9be37f", "#7fd8f5", "#a78bfa", "#ff66cc", "#ffffff", "#000000", "#222222", "#fdf6c3"];
  for (const [theme, paper] of Object.entries(papers))
    for (const c of palette) it(`${c} on ${theme}`, () => expect(memberInkContrast(c, paper)).toBeGreaterThanOrEqual(4.5));
});

describe("needsDivider across midnight", () => {
  it("adds a divider when the calendar day changes, even 10 minutes later", () => {
    const a = new Date(2026, 11, 13, 23, 55).getTime();
    const b = new Date(2026, 11, 14, 0, 5).getTime();
    expect(needsDivider(a, b)).toBe(true);
    expect(needsDivider(a, a + 60_000)).toBe(false);
  });
});

describe("plainPreview", () => {
  it("drops markdown marks", () => {
    expect(plainPreview("## Plan\n\n- **Do** the [thing](http://x.y)\n- `code` here")).toBe("Plan Do the thing code here");
  });
});

describe("people and their crew from a shared chat", () => {
  it("a person, someone's crew, and a steady colour", () => {
    const kim = roomMember("room:Kim Lee");
    expect(kim).toMatchObject({ id: "room:Kim Lee", name: "Kim Lee", person: true });
    expect(roomMember("room:Bo (Kim's crew)")).toMatchObject({ name: "Bo (Kim's crew)", person: false });
    expect(roomMember("room:Kim Lee").color).toBe(kim.color);
    expect(roomMember("room: ").name).toBe("Someone");
  });
  it("lists each speaker once, in order", () => {
    const list = roomMembers([{ speaker: "room:Kim" }, { speaker: "c1" }, {}, { speaker: "room:Bo (Kim's crew)" }, { speaker: "room:Kim" }]);
    expect(list.map((m) => m.name)).toEqual(["Kim", "Bo (Kim's crew)"]);
  });
  it("initials", () => {
    expect(initials("Kim Lee")).toBe("KL");
    expect(initials("Bo (Kim's crew)")).toBe("B");
    expect(initials("sam")).toBe("S");
  });
});
