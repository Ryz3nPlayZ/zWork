import { describe as group, expect, it, vi } from "vitest";
import { describe, isNoise, windowErrorReporter } from "./windowErrors";

const ORIGIN = "tauri://localhost";

group("errors outside React", () => {
  it("skips ResizeObserver noise, opaque cross-origin errors, extensions and other sites", () => {
    expect(isNoise({ message: "ResizeObserver loop completed with undelivered notifications." }, ORIGIN)).toBe(true);
    expect(isNoise({ message: "Script error." }, ORIGIN)).toBe(true);
    expect(isNoise({ message: "x", filename: "chrome-extension://abc/content.js" }, ORIGIN)).toBe(true);
    expect(isNoise({ message: "x", stack: "Error: x\n    at moz-extension://abc/c.js:1:1" }, ORIGIN)).toBe(true);
    expect(isNoise({ message: "x", filename: "https://cdn.example.com/a.js" }, ORIGIN)).toBe(true);
  });

  it("keeps our own errors, including the tauri:// origin and no filename", () => {
    expect(isNoise({ message: "TypeError: x", filename: "tauri://localhost/assets/index-abc.js" }, ORIGIN)).toBe(false);
    expect(isNoise({ message: "TypeError: x", filename: "http://localhost:1420/src/App.tsx" }, "http://localhost:1420")).toBe(false);
    expect(isNoise({ message: "TypeError: x" }, ORIGIN)).toBe(false);
  });

  it("sends each distinct error once, and caps a page load", () => {
    const send = vi.fn();
    const report = windowErrorReporter(send, ORIGIN);
    report({ message: "TypeError: a" }, "window");
    report({ message: "TypeError: a" }, "window");
    report({ message: "TypeError: a" }, "promise");
    expect(send.mock.calls).toEqual([
      [{ message: "TypeError: a", component: "window" }],
      [{ message: "TypeError: a", component: "promise" }],
    ]);
    for (let i = 0; i < 50; i++) report({ message: `Error ${i}` }, "window");
    expect(send).toHaveBeenCalledTimes(20);
  });

  it("skips cancelled fetches and drops the Uncaught prefix", () => {
    expect(isNoise({ message: "AbortError: signal is aborted without reason" }, ORIGIN)).toBe(true);
    const send = vi.fn();
    windowErrorReporter(send, ORIGIN)({ message: "Uncaught Error: 500 Internal Server Error: body" }, "window");
    expect(send).toHaveBeenCalledWith({ message: "Error: 500 Internal Server Error: body", component: "window" });
  });

  it("names a rejected non-Error only by its type, never its contents", () => {
    expect(describe(new RangeError("bad")).message).toBe("RangeError: bad");
    expect(describe("Dear Ana, about the contract").message).toBe("Unhandled rejection: string");
    expect(describe({ text: "private" }).message).toBe("Unhandled rejection: object");
    expect(describe(null).message).toBe("Unhandled rejection: null");
  });
});
