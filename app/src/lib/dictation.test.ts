import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const unlisten = vi.fn();
let send: (payload: unknown) => void = () => {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_: string, cb: (e: { payload: unknown }) => void) => {
    send = (payload) => cb({ payload });
    return unlisten;
  },
}));

import { WindowsSpeech } from "./dictation";

// The host is asked to start only after the listener is in place.
const flush = () => vi.waitFor(() => expect(invoke).toHaveBeenCalled());

function started() {
  const rec = new WindowsSpeech();
  const texts: string[] = [];
  const errors: string[] = [];
  rec.lang = "en-US";
  rec.onresult = (e) => texts.push(e.results.map((r) => r[0].transcript).join("|"));
  rec.onerror = (e) => errors.push(e.error);
  rec.onend = vi.fn();
  rec.start();
  return { rec, texts, errors };
}

describe("WindowsSpeech (dictation in WebView2)", () => {
  beforeEach(() => {
    invoke.mockReset().mockResolvedValue(undefined);
    unlisten.mockReset();
  });

  it("starts the host recognizer in the chosen language", async () => {
    started();
    await flush();
    expect(invoke).toHaveBeenCalledWith("dictation_start", { lang: "en-US" });
  });

  it("keeps finished phrases and replaces the words still being heard", async () => {
    const { texts } = started();
    await flush();
    send({ kind: "partial", text: "hel" });
    send({ kind: "partial", text: "hello" });
    send({ kind: "final", text: "hello there" });
    send({ kind: "partial", text: "how" });
    expect(texts).toEqual(["hel", "hello", "hello there", "hello there|how"]);
  });

  it("passes errors on in the browser's codes and ends once", async () => {
    const { rec, texts, errors } = started();
    await flush();
    send({ kind: "error", code: "service-not-allowed" });
    send({ kind: "end" });
    send({ kind: "partial", text: "late" });
    send({ kind: "end" });
    expect(errors).toEqual(["service-not-allowed"]);
    expect(texts).toEqual([]);
    expect(rec.onend).toHaveBeenCalledTimes(1);
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("ends the session when the host can't start", async () => {
    invoke.mockRejectedValue("no");
    const { rec, errors } = started();
    await vi.waitFor(() => expect(errors).toEqual(["audio-capture"]));
    expect(rec.onend).toHaveBeenCalledTimes(1);
  });

  it("stop asks the host to stop", async () => {
    const { rec } = started();
    await flush();
    rec.stop();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("dictation_stop"));
  });
});
