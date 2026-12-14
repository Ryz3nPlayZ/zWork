import { describe, expect, it } from "vitest";
import { splitVisuals } from "./Visuals";

describe("splitVisuals", () => {
  it("separates closed chart and diagram blocks from the text around them", () => {
    const segs = splitVisuals('Before\n```chart\n{"x":1}\n```\nMiddle\n```mermaid\nflowchart LR\n A-->B\n```\nAfter');
    expect(segs).toEqual([
      { kind: "text", text: "Before\n" },
      { kind: "visual", lang: "chart", code: '{"x":1}', open: false },
      { kind: "text", text: "\nMiddle\n" },
      { kind: "visual", lang: "mermaid", code: "flowchart LR\n A-->B", open: false },
      { kind: "text", text: "\nAfter" },
    ]);
  });

  it("marks a block whose closing fence hasn't arrived as open", () => {
    expect(splitVisuals('Here\n```chart\n{"type": "ba')).toEqual([
      { kind: "text", text: "Here\n" },
      { kind: "visual", lang: "chart", code: '{"type": "ba', open: true },
    ]);
  });

  it("hides a fence that is still being typed", () => {
    expect(splitVisuals("Here\n```cha")).toEqual([{ kind: "text", text: "Here\n" }]);
  });

  it("leaves other code blocks alone", () => {
    expect(splitVisuals("```python\nprint(1)\n```")).toEqual([{ kind: "text", text: "```python\nprint(1)\n```" }]);
  });
});
