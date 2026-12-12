import { useEffect, useRef, useState } from "react";
import { useMicrophone } from "voice-glow";
import { IS_TAURI, isWindows } from "./platform";

type HostEvent = ({ kind: "partial" | "final"; text: string } | { kind: "error"; code: string } | { kind: "end" }) & {
  session?: number;
};

/** A random id for each run, so the tail of a stopped run can't reach the
 *  next one. Random rather than counted: the main window and the overlay
 *  each load this module, and the host sends every event to both. */
export function newSessionId(): number {
  const [hi, lo] = crypto.getRandomValues(new Uint32Array(2));
  // 53 bits, the most a JS number holds exactly; never 0.
  return (hi & 0x1fffff) * 2 ** 32 + lo || 1;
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

// The Web Speech API has no lib.dom types; WebKit only ships the prefixed name.
const SpeechCtor: any =
  typeof window !== "undefined"
    ? // WebView2 lists webkitSpeechRecognition, but it never hears anything.
      (IS_TAURI && isWindows() ? WindowsSpeech : null) ||
      (window as any).SpeechRecognition ||
      (window as any).webkitSpeechRecognition
    : null;

/** False only in older browsers; the mic button is hidden there. */
export const dictationSupported = !!SpeechCtor;

/** The language you speak when dictating; empty = the computer's language. */
export const DICTATION_LANG_KEY = "zwork.dictation.lang";

export function dictationLang(): string {
  try {
    return window.localStorage.getItem(DICTATION_LANG_KEY) || navigator.language || "en-US";
  } catch {
    return navigator.language || "en-US";
  }
}

/** "mic" = microphone blocked; "speech" = speech recognition turned off for the app. */
export type DictationBlock = "mic" | "speech" | null;

/**
 * Speech-to-text into the composer. Words land in the text as they are heard
 * (after whatever was already typed) and stay there when listening stops;
 * nothing is sent. The mic only feeds the glow's `level`.
 */
export function useDictation(getText: () => string, setText: (text: string) => void) {
  const [listening, setListening] = useState(false);
  const [blocked, setBlocked] = useState<DictationBlock>(null);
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

  // Must run inside the click (or key) handler: the mic needs a user gesture.
  const start = () => {
    if (!SpeechCtor || recRef.current) return;
    setBlocked(null);
    const rec = new SpeechCtor();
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
    };
    rec.onend = () => {
      recRef.current = null;
      setListening(false);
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

  return { listening, blocked, level, start, stop, dismissBlocked: () => setBlocked(null) };
}
