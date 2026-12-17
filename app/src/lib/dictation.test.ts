import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const unlisten = vi.fn();
let deliver: (payload: unknown) => void = () => {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_: string, cb: (e: { payload: unknown }) => void) => {
    deliver = (payload) => cb({ payload });
    return unlisten;
  },
}));

import { WindowsSpeech } from "./dictation";

// The host is asked to start only after the listener is in place.
const flush = () => vi.waitFor(() => expect(invoke).toHaveBeenCalled());

/** The session number the window gave the host at its latest start. */
const session = () => invoke.mock.calls.filter((c) => c[0] === "dictation_start").slice(-1)[0]?.[1].session;

/** An event from the host for the session now running. */
const send = (payload: object) => deliver({ session: session(), ...payload });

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
    expect(invoke).toHaveBeenCalledWith("dictation_start", { lang: "en-US", session: expect.any(Number) });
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
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("dictation_stop", { session: session() }));
  });

  it("a stop before the host was asked to start ends without starting it", async () => {
    const { rec } = started();
    rec.stop();
    await vi.waitFor(() => expect(rec.onend).toHaveBeenCalledTimes(1));
    expect(invoke).not.toHaveBeenCalledWith("dictation_start", expect.anything());
  });

  it("a stop while the host is starting is sent again once it has started", async () => {
    let started_: () => void = () => {};
    invoke.mockImplementation((cmd: string) =>
      cmd === "dictation_start" ? new Promise<void>((r) => (started_ = r)) : Promise.resolve(),
    );
    const { rec } = started();
    await flush();
    rec.stop();
    started_();
    await vi.waitFor(() =>
      expect(invoke.mock.calls.filter((c) => c[0] === "dictation_stop")).toEqual([
        ["dictation_stop", { session: session() }],
        ["dictation_stop", { session: session() }],
      ]),
    );
  });

  it("ignores the tail of the previous session", async () => {
    const first = started();
    await flush();
    const old = session();
    first.rec.stop();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("dictation_stop", { session: old }));
    const next = started();
    await vi.waitFor(() => expect(session()).not.toBe(old));
    deliver({ session: old, kind: "final", text: "late words" });
    deliver({ session: old, kind: "end" });
    send({ kind: "partial", text: "new" });
    expect(next.texts).toEqual(["new"]);
    expect(next.rec.onend).not.toHaveBeenCalled();
  });
});

describe("dictation session ids", () => {
  it("differ between windows, which each load their own copy of the module", async () => {
    vi.resetModules();
    const main = (await import("./dictation")).newSessionId();
    vi.resetModules();
    const overlay = (await import("./dictation")).newSessionId();
    expect(main).not.toBe(overlay);
    for (const id of [main, overlay]) {
      expect(Number.isSafeInteger(id) && id > 0).toBe(true);
    }
  });
});

describe("LocalSpeech (the speech model on this computer)", () => {
  it("shows words so far while you talk, then the whole clip when you stop", async () => {
    vi.useFakeTimers();
    const { api } = await import("./api");
    const { LocalSpeech } = await import("./dictation");
    let feed: (n: number) => void = () => {};
    vi.stubGlobal("AudioContext", class {
      sampleRate = 16000;
      destination = {};
      createScriptProcessor() {
        const node: any = { connect() {} };
        feed = (n) => node.onaudioprocess?.({ inputBuffer: { getChannelData: () => new Float32Array(n) } });
        return node;
      }
      createMediaStreamSource() {
        return { connect() {} };
      }
      close() {
        return Promise.resolve();
      }
    });
    // Node 20 has no navigator at all; newer Node has one without mediaDevices.
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) } });
    const clips: number[] = [];
    vi.spyOn(api, "transcribeDictation").mockImplementation(async (pcm: ArrayBuffer) => {
      clips.push(pcm.byteLength / 2);
      return { ok: true, text: clips.length === 1 ? "open the" : "open the settings" };
    });
    const rec = new LocalSpeech();
    const texts: string[] = [];
    rec.onresult = (e) => texts.push(e.results[0][0].transcript);
    rec.start();
    await vi.waitFor(() => expect(feed).not.toBe(undefined));
    await vi.advanceTimersByTimeAsync(0);

    feed(8000); // half a second: too short to write down yet
    await vi.advanceTimersByTimeAsync(1200);
    expect(clips).toEqual([]);

    feed(16000);
    await vi.advanceTimersByTimeAsync(1200);
    expect(clips).toEqual([24000]);
    expect(texts).toEqual(["open the"]);

    feed(8000);
    rec.stop();
    await vi.waitFor(() => expect(texts).toEqual(["open the", "open the settings"]));
    expect(clips).toEqual([24000, 32000]);
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });
});
