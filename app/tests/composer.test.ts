// Run with: node --test tests/  (from app/)
import { test } from "node:test";
import assert from "node:assert/strict";
import { pastedFiles } from "../src/lib/pastedFiles.ts";
import { placeMenu } from "../src/lib/menu.ts";

test("a pasted image is one file, though the clipboard lists it in both files and items", () => {
  const image = new File(["png"], "image.png", { type: "image/png" });
  const data = {
    files: [image],
    items: [{ kind: "file", getAsFile: () => image }],
  } as unknown as DataTransfer;
  assert.deepEqual(pastedFiles(data), [image]);
});

test("files come from items when the clipboard leaves files empty", () => {
  const image = new File(["png"], "image.png", { type: "image/png" });
  const data = {
    files: [],
    items: [{ kind: "string", getAsFile: () => null }, { kind: "file", getAsFile: () => image }],
  } as unknown as DataTransfer;
  assert.deepEqual(pastedFiles(data), [image]);
});

test("the menu's room above starts at the clipping page, not the window top", () => {
  // Home screen at a short window: pane at 5px, 38px drag band, page clipped from 43px.
  const page = { top: 43, bottom: 595 };
  const band = { top: 5, bottom: 43, height: 38 };
  const trigger = { top: 350, bottom: 382 };
  const p = placeMenu(trigger, [page], [band], 600);
  assert.equal(p.dropDown, false);
  assert.equal(p.maxHeight, 350 - 43 - 20);
});

test("a chat title laid over the top of the pane takes room from above", () => {
  const pane = { top: 5, bottom: 795 };
  const title = { top: 5, bottom: 55, height: 50 };
  const p = placeMenu({ top: 700, bottom: 732 }, [pane], [title], 800);
  assert.equal(p.maxHeight, 700 - 55 - 20);
});

test("the menu drops down when there is more room below", () => {
  const p = placeMenu({ top: 100, bottom: 132 }, [{ top: 43, bottom: 595 }], [], 600);
  assert.equal(p.dropDown, true);
  assert.equal(p.maxHeight, 595 - 132 - 20);
});
