import { describe, expect, it } from "vitest";
import { firstComponent, screenCrash } from "./screenCrash";

describe("screen crash report", () => {
  it("names the nearest component in both stack styles", () => {
    expect(firstComponent("\n    at ChatView (http://localhost:1420/src/ChatView.tsx:10:5)\n    at App")).toBe("ChatView");
    expect(firstComponent("\n    in MessageList (created by ChatView)\n    in ChatView")).toBe("MessageList");
    expect(firstComponent(null)).toBe("");
    expect(firstComponent("nothing useful")).toBe("");
  });

  it("sends the error type and message, capped", () => {
    const r = screenCrash(new TypeError("x is undefined"), "\n    at Card (a.js:1:1)");
    expect(r).toEqual({ message: "TypeError: x is undefined", component: "Card" });
    expect(screenCrash(new Error("y".repeat(5000)), "").message.length).toBe(1000);
    expect(screenCrash("thrown string", undefined).message).toBe("Error: thrown string");
  });
});
