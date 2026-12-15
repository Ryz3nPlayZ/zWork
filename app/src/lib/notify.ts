/**
 * System notifications (Settings › Notifications). zWork only sends one while
 * its window is in the background: when you're looking at it, the chat and the
 * Inbox badge already tell you.
 */
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IS_TAURI } from "./platform";
import { api } from "./api";
import { unreadMessages } from "./inbox";

export type NotifyPrefs = {
  /** A chat finished its work. */
  done: boolean;
  /** A chat stopped to ask you something or wait for your OK. */
  needsYou: boolean;
  /** A scheduled task left something new in the Inbox. */
  scheduled: boolean;
  sound: boolean;
};

const KEY = "zwork.notify";
const CHANGE = "zwork:notify-prefs";
const DEFAULTS: NotifyPrefs = { done: true, needsYou: true, scheduled: true, sound: false };

export const notificationsSupported = IS_TAURI;

export function loadNotifyPrefs(): NotifyPrefs {
  try {
    return { ...DEFAULTS, ...(JSON.parse(window.localStorage.getItem(KEY) ?? "{}") as Partial<NotifyPrefs>) };
  } catch {
    return DEFAULTS;
  }
}

export function saveNotifyPrefs(patch: Partial<NotifyPrefs>) {
  const next = { ...loadNotifyPrefs(), ...patch };
  try {
    window.localStorage.setItem(KEY, JSON.stringify(next));
  } catch {}
  window.dispatchEvent(new Event(CHANGE));
}

export function useNotifyPrefs(): NotifyPrefs {
  const [prefs, setPrefs] = useState(loadNotifyPrefs);
  useEffect(() => {
    const on = () => setPrefs(loadNotifyPrefs());
    window.addEventListener(CHANGE, on);
    return () => window.removeEventListener(CHANGE, on);
  }, []);
  return prefs;
}

/** Shows a notification now, whatever the window state. Used by the Test button. */
export function sendNotification(title: string, body: string): Promise<void> {
  if (!IS_TAURI) return Promise.resolve();
  return invoke<void>("notify", { title, body, sound: loadNotifyPrefs().sound });
}

/** Notifies only when that kind is switched on and zWork is in the background. */
export function notifyInBackground(kind: "done" | "needsYou" | "scheduled", title: string, body: string) {
  if (!IS_TAURI || !loadNotifyPrefs()[kind]) return;
  if (document.hasFocus() && document.visibilityState === "visible") return;
  void sendNotification(title, body).catch(() => {});
}

/**
 * Watches the Inbox's unread count while zWork runs, so a scheduled task that
 * finishes while you're elsewhere still reaches you. Returns a stop function.
 */
export function watchInbox(onCount: (n: number) => void): () => void {
  let last: number | null = null;
  let stopped = false;
  const tick = async () => {
    try {
      const { items, unread_count } = await api.listInbox(true);
      if (stopped) return;
      if (last !== null && unread_count > last) {
        const newest = [...items].sort((a, b) => b.created_at - a.created_at)[0];
        notifyInBackground("scheduled", newest?.title || "New in your Inbox", newest?.body?.slice(0, 140) || "A scheduled task finished.");
      }
      last = unread_count;
      onCount(unreadMessages(items));
    } catch {}
  };
  void tick();
  const id = window.setInterval(() => void tick(), 60_000);
  return () => {
    stopped = true;
    window.clearInterval(id);
  };
}
