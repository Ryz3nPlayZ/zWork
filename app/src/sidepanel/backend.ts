// Talks to the zWork app running on this computer. The side panel can only
// reach the chat routes, with the key it got by pairing (see extension_pair.rs).

// zwork.port lets a test copy of zWork run beside the real one.
const BASE = `http://127.0.0.1:${localStorage.getItem("zwork.port") || 8787}`;
const KEY = "zwork.extKey";

export const NOT_RUNNING = "zWork isn't open. Open the zWork app on this computer, then try again.";

export const getKey = () => localStorage.getItem(KEY);
export const clearKey = () => localStorage.removeItem(KEY);

export class Unpaired extends Error {}

export async function pair(code: string): Promise<void> {
  let res: Response;
  try {
    res = await fetch(`${BASE}/api/extension/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
  } catch {
    throw new Error(NOT_RUNNING);
  }
  const body = await res.json().catch(() => ({}));
  if (!res.ok || !body.key) throw new Error(body.error || "That didn't work. Show a new code in zWork and try again.");
  localStorage.setItem(KEY, body.key);
}

export async function call(path: string, init: RequestInit = {}): Promise<Response> {
  let res: Response;
  try {
    res = await fetch(`${BASE}${path}`, {
      ...init,
      headers: { "content-type": "application/json", "x-zwork-ext-key": getKey() ?? "", ...init.headers },
    });
  } catch (e) {
    if ((e as Error).name === "AbortError") throw e;
    throw new Error(NOT_RUNNING);
  }
  if (res.status === 401) {
    clearKey();
    throw new Unpaired();
  }
  return res;
}

export const post = (path: string, body?: unknown) =>
  call(path, { method: "POST", body: body === undefined ? undefined : JSON.stringify(body) });

/** POST /api/chat/stream and hand each SSE `data:` event to onEvent. */
export async function streamChat(body: unknown, onEvent: (ev: any) => void, signal: AbortSignal) {
  const res = await call("/api/chat/stream", { method: "POST", body: JSON.stringify(body), signal });
  if (!res.ok || !res.body) throw new Error((await res.text().catch(() => "")) || `zWork answered ${res.status}.`);
  const reader = res.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true });
    let cut;
    while ((cut = buf.indexOf("\n\n")) >= 0) {
      const frame = buf.slice(0, cut);
      buf = buf.slice(cut + 2);
      const data = frame
        .split("\n")
        .filter((l) => l.startsWith("data:"))
        .map((l) => l.slice(5).trimStart())
        .join("\n");
      if (!data) continue;
      let ev;
      try {
        ev = JSON.parse(data);
      } catch {
        continue; // a frame that isn't JSON (keep-alive)
      }
      onEvent(ev);
      // The server can hold the stream open after the run ends, so the run's own end event finishes it.
      if (ev.type === "done" || ev.type === "end") return void reader.cancel().catch(() => {});
    }
  }
}
