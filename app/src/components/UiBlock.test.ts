import { describe, expect, it } from "vitest";
import { parseUi } from "./UiBlock";
import { splitVisuals } from "./Visuals";

describe("parseUi", () => {
  it("groups neighbouring lines of a kind and keeps their order", () => {
    const code = [
      '{"type":"stat","label":"Spent","value":"$1,240","note":"12% under"}',
      '{"type":"stat","label":"Left","value":310}',
      '{"type":"table","columns":["Plan","Price"]}',
      '{"type":"row","cells":["Basic","$9"]}',
      '{"type":"row","cells":["Pro",19]}',
      '{"type":"choice","text":"Basic"}',
      '{"type":"choice","text":"Pro"}',
    ].join("\n");
    expect(parseUi(code)).toEqual([
      { kind: "stats", items: [{ type: "stat", label: "Spent", value: "$1,240", note: "12% under" }, { type: "stat", label: "Left", value: "310", note: undefined }] },
      { kind: "table", columns: ["Plan", "Price"], rows: [["Basic", "$9"], ["Pro", "19"]] },
      { kind: "choices", items: ["Basic", "Pro"] },
    ]);
  });

  it("shows the lines that are done while the last one is still streaming", () => {
    expect(parseUi('{"type":"card","title":"Rent"}\n{"type":"item","te')).toEqual([{ kind: "card", title: "Rent", text: undefined }]);
  });

  it("skips lines it can't use instead of failing the block", () => {
    expect(parseUi('not json\n{"type":"mystery"}\n{"type":"item","text":"Milk","note":"$3"}')).toEqual([
      { kind: "list", items: [{ type: "item", text: "Milk", note: "$3" }] },
    ]);
  });
});

describe("parseUi edge cases", () => {
  it("keeps a row that has no table line before it as data, not as a header", () => {
    expect(parseUi('{"type":"row","cells":["Monthly","$19"]}\n{"type":"item","text":"Milk","note":3}')).toEqual([
      { kind: "table", columns: [], rows: [["Monthly", "$19"]] },
      { kind: "list", items: [{ type: "item", text: "Milk", note: "3" }] },
    ]);
  });
});

describe("splitVisuals with ui blocks", () => {
  it("draws an open ui block instead of showing its JSON", () => {
    expect(splitVisuals('Pick one\n```ui\n{"type":"choice","text":"A"}')).toEqual([
      { kind: "text", text: "Pick one\n" },
      { kind: "visual", lang: "ui", code: '{"type":"choice","text":"A"}', open: true },
    ]);
  });

  it("hides a ui fence that is still being typed", () => {
    expect(splitVisuals("Pick one\n```u")).toEqual([{ kind: "text", text: "Pick one\n" }]);
  });
});
