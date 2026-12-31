import { describe, expect, it } from "vitest";
import { parseUi, writtenOut } from "./UiBlock";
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

describe("cards for places, products and people", () => {
  it("puts neighbours in one row and leaves plain cards alone", () => {
    const code = [
      '{"type":"card","title":"The Middle House","url":"https://hotel.example/a","meta":"Jing\'an, 4.7 stars","tags":["Pool",24],"text":"Quiet"}',
      '{"type":"card","title":"Bund Hotel","meta":"$180"}',
      '{"type":"card","title":"My tip","text":"Book early"}',
    ].join("\n");
    expect(parseUi(code)).toEqual([
      {
        kind: "picks",
        items: [
          { title: "The Middle House", text: "Quiet", url: "https://hotel.example/a", meta: "Jing'an, 4.7 stars", tags: ["Pool", "24"] },
          { title: "Bund Hotel", text: undefined, meta: "$180" },
        ],
      },
      { kind: "card", title: "My tip", text: "Book early" },
    ]);
  });

  it("drops a link that isn't a web page", () => {
    expect(parseUi('{"type":"card","title":"A","url":"javascript:alert(1)"}')).toEqual([{ kind: "card", title: "A", text: undefined }]);
  });
});

describe("writtenOut", () => {
  it("writes a block out as text and leaves the rest of the reply alone", () => {
    const reply = [
      "Two hotels:",
      "```ui",
      '{"type":"card","title":"The Middle House","url":"https://hotel.example/a","meta":"$310","tags":["Pool","Gym"]}',
      '{"type":"card","title":"Lane 88","text":"No website"}',
      '{"type":"stat","label":"Nights","value":3,"note":"in May"}',
      '{"type":"table","columns":["Day","Plan"]}',
      '{"type":"row","cells":["Mon","Arrive"]}',
      '{"type":"choice","text":"Book it"}',
      "```",
      "```js",
      "let ui = 1;",
      "```",
    ].join("\n");
    expect(writtenOut(reply)).toBe(
      [
        "Two hotels:",
        "- [The Middle House](https://hotel.example/a). $310. Pool, Gym",
        "",
        "**Lane 88**",
        "No website",
        "",
        "- Nights: 3, in May",
        "",
        "| Day | Plan |",
        "| --- | --- |",
        "| Mon | Arrive |",
        "",
        "- Book it",
        "```js",
        "let ui = 1;",
        "```",
      ].join("\n"),
    );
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
