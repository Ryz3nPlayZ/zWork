import { useEffect, useRef, useState } from "react";
import { useMicrophone } from "voice-glow";
import { api, IS_WEB, type SpeechModel } from "./api";
import { cleanDictation, savedWordFixes } from "./dictationText";
import { IS_TAURI, isWindows } from "./platform";

type HostEvent = ({ kind: "partial" | "final"; text: string } | { kind: "error"; code: string } | { kind: "end" }) & {
  session?: number;
};

/** A random id for each run, so the tail of a stopped run can't reach the
 *  next one. Random rather than counted: the main window and the overlay
 *  each load this module, and the host sends every event to both. */
export function newSessionId(): number {
  // 53 bits, the most a JS number holds exactly; never 0.
  return Number(crypto.getRandomValues(new BigUint64Array(1))[0] >> 11n) || 1;
}

/**
 * WebView2 has no browser speech recognizer, so on Windows the desktop host
 * runs Windows' own and sends `dictation` events. This wraps them in the
 * browser recognizer's shape, so `useDictation` treats both alike.
 */
export class WindowsSpeech {
  continuous = true;
  interimResults = true;
  lang = "";
  onresult: ((e: { results: { transcript: string }[][] }) => void) | null = null;
  onerror: ((e: { error: string }) => void) | null = null;
  onend: (() => void) | null = null;
  private finals: string[] = [];
  private partial = "";
  private unlisten: (() => void) | null = null;
  private ended = false;
  private stopped = false;
  private session = 0;

  start() {
    const session = (this.session = newSessionId());
    void (async () => {
      try {
        const [{ invoke }, { listen }] = await Promise.all([
          import("@tauri-apps/api/core"),
          import("@tauri-apps/api/event"),
        ]);
        const off = await listen<HostEvent>("dictation", (e) => {
          if (e.payload.session === session) this.handle(e.payload);
        });
        if (this.ended) off();
        else this.unlisten = off;
        // Stopped before the host was even asked: don't start it.
        if (this.stopped) return this.handle({ kind: "end" });
        await invoke("dictation_start", { lang: this.lang, session });
        // Stopped while the host was starting: that stop came too early to land.
        if (this.stopped) await invoke("dictation_stop", { session });
      } catch {
        this.handle({ kind: "error", code: "audio-capture" });
        this.handle({ kind: "end" });
      }
    })();
  }

  stop() {
    this.stopped = true;
    const session = this.session;
    void import("@tauri-apps/api/core").then(({ invoke }) => invoke("dictation_stop", { session })).catch(() => {});
  }

  abort() {
    this.stop();
  }

  handle(e: HostEvent) {
    if (this.ended) return;
    if (e.kind === "partial" || e.kind === "final") {
      if (e.kind === "final") {
        this.finals.push(e.text);
        this.partial = "";
      } else this.partial = e.text;
      const results = [...this.finals, this.partial].filter(Boolean).map((transcript) => [{ transcript }]);
      this.onresult?.({ results });
    } else if (e.kind === "error") {
      this.onerror?.({ error: e.code });
    } else {
      this.ended = true;
      this.unlisten?.();
      this.unlisten = null;
      this.onend?.();
    }
  }
}

/** 16 kHz mono 16-bit samples, what the speech model takes. */
export function toPcm16(chunks: Float32Array[], rate: number): Int16Array {
  const total = chunks.reduce((n, c) => n + c.length, 0);
  const all = new Float32Array(total);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  const step = rate / 16000;
  const out = new Int16Array(Math.floor((total - 1) / step) + (total ? 1 : 0));
  for (let k = 0; k < out.length; k++) {
    const pos = k * step;
    const i = Math.floor(pos);
    const v = all[i] + ((all[i + 1] ?? all[i]) - all[i]) * (pos - i);
    out[k] = Math.max(-1, Math.min(1, v)) * 0x7fff;
  }
  return out;
}

/** How often words so far are written down while you talk, and up to how long a clip. */
const PARTIAL_EVERY_MS = 1200;
const PARTIAL_MAX_SECONDS = 28;

/**
 * On the computer, the speech model meetings use writes down what you say:
 * offline, and better at names and punctuation than the browser's recognizer.
 * Words so far show while you talk; the whole clip is written again when you
 * stop. Same shape as the browser recognizer.
 */
export class LocalSpeech {
  continuous = true;
  interimResults = true;
  lang = "";
  onresult: ((e: { results: { transcript: string }[][] }) => void) | null = null;
  onerror: ((e: { error: string }) => void) | null = null;
  onend: (() => void) | null = null;
  /** Recording is over and the model is writing it down. */
  onwriting: (() => void) | null = null;
  private chunks: Float32Array[] = [];
  private stream: MediaStream | null = null;
  private ctx: AudioContext | null = null;
  private stopped = false;
  private aborted = false;
  private ended = false;
  private partialTimer: ReturnType<typeof setInterval> | null = null;
  private partialBusy = false;

  start() {
    void (async () => {
      try {
        this.stream = await navigator.mediaDevices.getUserMedia({
          audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 },
        });
      } catch (e: any) {
        this.onerror?.({ error: e?.name === "NotAllowedError" || e?.name === "SecurityError" ? "not-allowed" : "audio-capture" });
        return this.end();
      }
      if (this.stopped) return this.finish();
      const ctx = (this.ctx = new AudioContext());
      const node = ctx.createScriptProcessor(4096, 1, 1);
      node.onaudioprocess = (e) => this.chunks.push(e.inputBuffer.getChannelData(0).slice());
      ctx.createMediaStreamSource(this.stream).connect(node);
      // A ScriptProcessor only runs while connected to an output; it writes silence.
      node.connect(ctx.destination);
      if (this.interimResults) this.partialTimer = setInterval(() => void this.partial(), PARTIAL_EVERY_MS);
    })();
  }

  /** Writes down what's been said so far, one request at a time. */
  private async partial() {
    const rate = this.ctx?.sampleRate ?? 16000;
    const samples = this.chunks.reduce((n, c) => n + c.length, 0);
    if (this.partialBusy || this.stopped || samples < rate * 0.8 || samples > rate * PARTIAL_MAX_SECONDS) return;
    this.partialBusy = true;
    try {
      const pcm = toPcm16(this.chunks, rate);
      const fixes = savedWordFixes();
      const words = fixes.map((f) => f.meant).filter(Boolean).join(", ");
      const r = await api.transcribeDictation(pcm.buffer as ArrayBuffer, this.lang, words);
      const text = r.ok ? cleanDictation(r.text ?? "", fixes, this.lang) : "";
      // The final pass owns the box once you stop.
      if (text && !this.stopped && !this.aborted) this.onresult?.({ results: [[{ transcript: text }]] });
    } catch {
      /* a missed partial: the final pass still runs */
    } finally {
      this.partialBusy = false;
    }
  }

  stop() {
    if (this.stopped) return;
    this.stopped = true;
    // Still waiting for the mic: start() finishes once it has it.
    if (this.stream) void this.finish();
  }

  abort() {
    this.aborted = true;
    this.stop();
  }

  private async finish() {
    if (this.partialTimer) clearInterval(this.partialTimer);
    const rate = this.ctx?.sampleRate ?? 16000;
    this.stream?.getTracks().forEach((t) => t.stop());
    void this.ctx?.close();
    const pcm = toPcm16(this.chunks, rate);
    this.chunks = [];
    // Under a quarter second is a slip of the finger, not speech.
    if (this.aborted || pcm.length < 4000) return this.end();
    this.onwriting?.();
    const fixes = savedWordFixes();
    try {
      const words = fixes.map((f) => f.meant).filter(Boolean).join(", ");
      const r = await api.transcribeDictation(pcm.buffer as ArrayBuffer, this.lang, words);
      const text = r.ok ? cleanDictation(r.text ?? "", fixes, this.lang) : "";
      if (!r.ok) this.onerror?.({ error: "failed" });
      else if (text && !this.aborted) this.onresult?.({ results: [[{ transcript: text }]] });
    } catch {
      this.onerror?.({ error: "failed" });
    }
    this.end();
  }

  private end() {
    if (this.ended) return;
    this.ended = true;
    this.onend?.();
  }
}

// The Web Speech API has no lib.dom types; WebKit only ships the prefixed name.
const SpeechCtor: any =
  typeof window !== "undefined"
    ? // WebView2 lists webkitSpeechRecognition, but it never hears anything.
      (IS_TAURI && isWindows() ? WindowsSpeech : null) ||
      (window as any).SpeechRecognition ||
      (window as any).webkitSpeechRecognition
    : null;

/** False only in older browsers; the mic button is hidden there. The
 *  desktop app always has the local speech model. */
export const dictationSupported = !IS_WEB || !!SpeechCtor;

/** The language you speak when dictating; empty = the computer's language. */
export const DICTATION_LANG_KEY = "zwork.dictation.lang";

export function dictationLang(): string {
  try {
    return window.localStorage.getItem(DICTATION_LANG_KEY) || navigator.language || "en-US";
  } catch {
    return navigator.language || "en-US";
  }
}

/** "mic" = microphone blocked; "speech" = speech recognition turned off for
 *  the app; "failed" = the speech model couldn't write it down. */
export type DictationBlock = "mic" | "speech" | "failed" | null;

/**
 * Speech-to-text into the composer. Words land in the text as they are heard
 * (after whatever was already typed) and stay there when listening stops;
 * nothing is sent. The mic only feeds the glow's `level`.
 */
export function useDictation(getText: () => string, setText: (text: string) => void) {
  const [listening, setListening] = useState(false);
  const [blocked, setBlocked] = useState<DictationBlock>(null);
  const [writing, setWriting] = useState(false);
  // The speech model while it downloads, shown when nothing else can listen meanwhile.
  const [preparing, setPreparing] = useState<SpeechModel | null>(null);
  const localReady = useRef(false);
  const recRef = useRef<any>(null);
  const mic = useMicrophone();
  const audio = useRef<AudioContext | null>(null);
  const meter = useRef<{ an: AnalyserNode; buf: Float32Array<ArrayBuffer> } | null>(null);
  const lastHeard = useRef(0);
  const io = useRef({ getText, setText });
  io.current = { getText, setText };

  const stop = () => {
    recRef.current?.stop();
    mic.stop();
  };

  useEffect(() => {
    const ctx = audio.current;
    if (!mic.stream || !ctx) return;
    const an = ctx.createAnalyser();
    an.fftSize = 512;
    const src = ctx.createMediaStreamSource(mic.stream);
    src.connect(an);
    meter.current = { an, buf: new Float32Array(an.fftSize) };
    return () => {
      src.disconnect();
      meter.current = null;
    };
  }, [mic.stream]);

  // 0–1 for the glow, read every frame: the mic's loudness, or failing that
  // (WebKit can hand back a silent track while recognition holds the mic)
  // a pulse each time new words are recognised.
  const level = () => {
    let rms = 0;
    const m = meter.current;
    if (m) {
      m.an.getFloatTimeDomainData(m.buf);
      for (const v of m.buf) rms += v * v;
      rms = Math.sqrt(rms / m.buf.length);
    }
    const heard = Math.max(0, 0.75 - (performance.now() - lastHeard.current) / 900);
    return Math.min(1, Math.max(rms * 10, heard));
  };

  useEffect(() => {
    if (IS_WEB) return;
    api.dictationStatus().then(
      (s) => (localReady.current = s.ready),
      () => {},
    );
  }, []);

  useEffect(() => {
    if (!preparing) return;
    const t = setInterval(() => {
      api.dictationStatus().then((s) => {
        localReady.current = s.ready;
        setPreparing(s.ready ? null : s);
      }, () => {});
    }, 1000);
    return () => clearInterval(t);
  }, [!!preparing]);

  // Must run inside the click (or key) handler: the mic needs a user gesture.
  const start = () => {
    if (recRef.current) return;
    setBlocked(null);
    const local = !IS_WEB && localReady.current;
    if (!IS_WEB && !local) {
      // Fetches the model once (shared with meetings); the browser's
      // recognizer, where there is one, listens in the meantime.
      void api.warmDictation().catch(() => {});
      if (!SpeechCtor) {
        setPreparing((p) => p ?? { ready: false, bytes: 0, download: { active: true, done: 0, total: 0, error: null } });
        return;
      }
    }
    const rec = local ? new LocalSpeech() : new SpeechCtor();
    if (local) {
      void api.warmDictation().catch(() => {}); // load the model while you talk
      rec.onwriting = () => {
        setListening(false);
        setWriting(true);
        mic.stop();
      };
    }
    rec.continuous = true;
    rec.interimResults = true;
    rec.lang = dictationLang();
    const typed = io.current.getText().trimEnd();
    const lead = typed ? `${typed} ` : "";
    rec.onresult = (e: any) => {
      lastHeard.current = performance.now();
      // WebKit's segments don't carry the space between them ("HelloWhat can you do").
      const parts: string[] = [];
      for (let i = 0; i < e.results.length; i++) parts.push(e.results[i][0].transcript.trim());
      io.current.setText(lead + parts.filter(Boolean).join(" "));
    };
    rec.onerror = (e: any) => {
      // "no-speech" and "aborted" just end quietly.
      if (e.error === "not-allowed") setBlocked("mic");
      else if (e.error === "service-not-allowed") setBlocked("speech");
      else if (e.error === "failed") setBlocked("failed");
    };
    rec.onend = () => {
      recRef.current = null;
      setListening(false);
      setWriting(false);
      mic.stop();
    };
    recRef.current = rec;
    try {
      // Made inside the gesture so WebKit doesn't leave it suspended.
      audio.current ??= new AudioContext();
      void audio.current.resume();
      rec.start();
      setListening(true);
      void mic.start(); // glow only; if it fails, recognised words still pulse it
    } catch {
      recRef.current = null;
    }
  };

  useEffect(
    () => () => {
      recRef.current?.abort();
      void audio.current?.close();
    },
    [],
  );

  return {
    listening,
    writing,
    preparing,
    blocked,
    level,
    start,
    stop,
    dismissBlocked: () => setBlocked(null),
    dismissPreparing: () => setPreparing(null),
  };
}
