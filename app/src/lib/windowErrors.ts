import type { ScreenCrash } from "./screenCrash";

/** Most reports one page load sends; the backend throttles again per hour. */
const MAX_PER_LOAD = 20;

const EXTENSION = /\b(?:chrome|moz|safari-web|ms-browser)-extension:\/\//;

/** An uncaught error or rejected promise, reduced to what we look at. */
export interface WindowError {
  message: string;
  /** Script the error came from (`ErrorEvent.filename`), if known. */
  filename?: string;
  stack?: string;
}

/** Errors that aren't ours to report: ResizeObserver's harmless loop
 *  warning, cancelled fetches, cross-origin "Script error.", and anything
 *  from a browser extension or another site's script. */
export function isNoise(e: WindowError, origin: string): boolean {
  if (/ResizeObserver loop/i.test(e.message)) return true;
  if (/^AbortError\b/.test(e.message)) return true;
  if (/^Script error\.?$/i.test(e.message.trim())) return true;
  if (EXTENSION.test(e.filename ?? "") || EXTENSION.test(e.stack ?? "")) return true;
  // Scheme and host compared by hand: URL().origin is "null" for tauri://.
  const from = /^[a-z][\w+.-]*:\/\/[^/?#]*/i.exec(e.filename ?? "")?.[0];
  return !!from && from.toLowerCase() !== origin.toLowerCase();
}

/** Turns window `error` and `unhandledrejection` events into reports for
 *  `/api/errors/render`, once per distinct message per page load. */
export function windowErrorReporter(send: (r: ScreenCrash) => void, origin: string) {
  const seen = new Set<string>();
  return (e: WindowError, where: "window" | "promise") => {
    if (!e.message || isNoise(e, origin)) return;
    // A bare ErrorEvent message reads "Uncaught Error: 500 ...": without the
    // prefix, the backend sees the status and drops the response body.
    const message = e.message.replace(/^Uncaught /, "").slice(0, 1000);
    const key = `${where}|${message}`;
    if (seen.has(key) || seen.size >= MAX_PER_LOAD) return;
    seen.add(key);
    send({ message, component: where });
  };
}

export function describe(value: unknown): { message: string; stack?: string } {
  if (value instanceof Error) return { message: `${value.name}: ${value.message}`, stack: value.stack };
  // Only the type: a rejected string or object can hold anything.
  return { message: `Unhandled rejection: ${value === null ? "null" : typeof value}` };
}

/** Listens for uncaught errors and rejected promises for the life of the page. */
export function installWindowErrorReports(send: (r: ScreenCrash) => void) {
  const report = windowErrorReporter(send, `${window.location.protocol}//${window.location.host}`);
  window.addEventListener("error", (ev) => {
    // Failed <img>/<script> loads also fire "error" on window (capture), without a message.
    if (!(ev instanceof ErrorEvent)) return;
    const d = ev.error ? describe(ev.error) : { message: ev.message };
    report({ ...d, filename: ev.filename }, "window");
  });
  window.addEventListener("unhandledrejection", (ev) => report(describe(ev.reason), "promise"));
}
