import { describe, expect, it } from "vitest";
import { applyWordFixes, cleanDictation, parseWordFixes } from "./dictationText";

describe("word fixes", () => {
  it("reads one fix per line and skips the rest", () => {
    expect(parseWordFixes("zee work -> zWork\nnot a fix\n  cloud → Claude \n -> nothing")).toEqual([
      { heard: "zee work", meant: "zWork" },
      { heard: "cloud", meant: "Claude" },
    ]);
  });

  it("replaces whole words in any case, and only whole words", () => {
    const fixes = parseWordFixes("cloud -> Claude");
    expect(applyWordFixes("Ask Cloud about the cloudy CLOUD.", fixes)).toBe("Ask Claude about the cloudy Claude.");
  });

  it("takes the meant side literally, apart from \\n", () => {
    expect(applyWordFixes("one new line two", parseWordFixes("new line -> \\n"))).toBe("one \n two");
    expect(applyWordFixes("price", parseWordFixes("price -> $1 (a+b)"))).toBe("$1 (a+b)");
  });
});

describe("cleanDictation", () => {
  it("drops English fillers with their commas and keeps the capital", () => {
    expect(cleanDictation("Um, so I think, uh, we should go.", [], "en-US")).toBe("So I think, we should go.");
    expect(cleanDictation("Book it um uh tomorrow uh.", [], "en")).toBe("Book it tomorrow.");
  });

  it("leaves words that only look like fillers", () => {
    const text = "An umbrella ahead, uh-huh, ER visit, Erm-like";
    expect(cleanDictation(text, [], "en-GB")).toBe(text);
  });

  it("keeps fillers outside English, where they can be real words", () => {
    expect(cleanDictation("Er kommt um acht.", [], "de-DE")).toBe("Er kommt um acht.");
  });

  it("tidies spaces and punctuation", () => {
    expect(cleanDictation("  Hello ,, world  .  ", [], "fr")).toBe("Hello, world.");
  });
});
