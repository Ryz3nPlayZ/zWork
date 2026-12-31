// Meeting recorder: the microphone half of a meeting recording.
//
// The webview owns the microphone (as dictation does), so it captures here and
// streams 16 kHz mono 16-bit samples to the backend every few seconds. What the
// computer plays (the other side of a call) is captured by the backend itself.
// One recorder for the whole app: it lives at module level so a recording keeps
// going while the person moves between pages.

import { useSyncExternalStore } from "react";
import { api } from "./api";

const TARGET_RATE = 16000;
const SEND_EVERY_MS = 5000;

export interface RecorderState {
  /** "starting": asking for the microphone and opening the recording */
  phase: "idle" | "starting" | "recording" | "stopping";
  id: string | null;
  /** ms since epoch */
  startedAt: number | null;
  systemAudio: boolean;
  error: string | null;
}

let state: RecorderState = { phase: "idle", id: null, startedAt: null, systemAudio: false, error: null };
const listeners = new Set<() => void>();

function set(patch: Partial<RecorderState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}

export function useRecorder(): RecorderState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}

export function recorderState() {
  return state;
}

// --- capture ---------------------------------------------------------------

let stream: MediaStream | null = null;
let ctx: AudioContext | null = null;
let node: ScriptProcessorNode | null = null;
let timer: ReturnType<typeof setInterval> | null = null;
let queued: Int16Array[] = [];
// fractional read position carried across buffers, so resampling has no seams
let pos = 0;
let sending: Promise<void> = Promise.resolve();

/** Linear resample to 16 kHz, then to 16-bit. */
function resample(input: Float32Array, fromRate: number): Int16Array {
  const step = fromRate / TARGET_RATE;
  const out: number[] = [];
  while (pos < input.length - 1) {
    const i = Math.floor(pos);
    const frac = pos - i;
    const v = input[i] * (1 - frac) + input[i + 1] * frac;
    out.push(Math.max(-1, Math.min(1, v)) * 0x7fff);
    pos += step;
  }
  pos -= input.length;
  return Int16Array.from(out);
}

function flush() {
  if (!state.id || queued.length === 0) return sending;
  const total = queued.reduce((n, c) => n + c.length, 0);
  const pcm = new Int16Array(total);
  let at = 0;
  for (const c of queued) {
    pcm.set(c, at);
    at += c.length;
  }
  queued = [];
  const id = state.id;
  // send in order; a dropped chunk only loses those seconds, not the meeting
  sending = sending.then(() =>
    api.sendMeetingAudio(id, pcm.buffer).then(
      () => undefined,
      () => undefined,
    ),
  );
  return sending;
}

async function openMic() {
  stream = await navigator.mediaDevices.getUserMedia({
    audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 },
  });
  ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  node = ctx.createScriptProcessor(4096, 1, 1);
  pos = 0;
  const rate = ctx.sampleRate;
  node.onaudioprocess = (e) => {
    queued.push(resample(e.inputBuffer.getChannelData(0), rate));
  };
  source.connect(node);
  // a ScriptProcessor only runs while connected to an output; it writes silence
  node.connect(ctx.destination);
  timer = setInterval(flush, SEND_EVERY_MS);
}

function closeMic() {
  if (timer) clearInterval(timer);
  timer = null;
  node?.disconnect();
  node = null;
  stream?.getTracks().forEach((t) => t.stop());
  stream = null;
  void ctx?.close();
  ctx = null;
}

function micError(e: unknown): string {
  const name = e instanceof DOMException ? e.name : "";
  if (name === "NotAllowedError" || name === "SecurityError")
    return "zWork isn't allowed to use the microphone. Turn it on for zWork in your computer's privacy settings, then try again.";
  if (name === "NotFoundError") return "No microphone was found. Plug one in or choose one in your sound settings.";
  return "The microphone couldn't be opened. Check that no other app is holding it, then try again.";
}

export async function startRecording(event?: string): Promise<void> {
  if (state.phase !== "idle") return;
  set({ phase: "starting", error: null });
  // ask for the microphone first: if that's refused, nothing is left half-open
  try {
    await openMic();
  } catch (e) {
    closeMic();
    set({ phase: "idle", error: micError(e) });
    return;
  }
  try {
    const r = await api.startMeeting(event);
    if (!r.ok || !r.id) throw new Error(r.error || "The recording couldn't start.");
    set({ phase: "recording", id: r.id, startedAt: r.started_at ?? Date.now(), systemAudio: !!r.system_audio });
  } catch (e) {
    closeMic();
    set({ phase: "idle", error: e instanceof Error ? e.message : String(e) });
  }
}

export async function stopRecording(): Promise<void> {
  if (state.phase !== "recording" || !state.id) return;
  const id = state.id;
  set({ phase: "stopping" });
  closeMic();
  await flush();
  try {
    await api.stopMeeting(id);
  } finally {
    set({ phase: "idle", id: null, startedAt: null, systemAudio: false });
  }
}

export function clearRecorderError() {
  if (state.error) set({ error: null });
}

/** After a reload, pick a live recording back up: the backend is still taking
 *  system audio, so reopen the microphone and keep going. */
export async function resumeIfRecording(): Promise<void> {
  if (state.phase !== "idle") return;
  try {
    const s = await api.meetingsStatus();
    const live = s.recording;
    if (!live || state.phase !== "idle") return;
    set({ phase: "recording", id: live.id, startedAt: live.started_at, systemAudio: live.system_audio });
    try {
      await openMic();
    } catch (e) {
      set({ error: micError(e) });
    }
  } catch {
    /* backend not up yet; nothing to resume */
  }
}
