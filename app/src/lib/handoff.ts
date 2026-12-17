/**
 * One-shot hand-offs between pages: Today opens a note or a mail thread by
 * setting it here and switching view; the page takes it once on mount.
 */

let pendingNote: string | null = null;
let pendingThread: string | null = null;
let pendingMeeting: string | null = null;

export function openNoteNext(id: string) {
  pendingNote = id;
}

export function takePendingNote(): string | null {
  const id = pendingNote;
  pendingNote = null;
  return id;
}

export function openThreadNext(id: string) {
  pendingThread = id;
}

export function takePendingThread(): string | null {
  const id = pendingThread;
  pendingThread = null;
  return id;
}

export function openMeetingNext(id: string) {
  pendingMeeting = id;
}

/** Reads without clearing: React's dev mode runs a state initializer twice. Clear with takePendingMeeting once mounted. */
export function peekPendingMeeting(): string | null {
  return pendingMeeting;
}

export function takePendingMeeting(): string | null {
  const id = pendingMeeting;
  pendingMeeting = null;
  return id;
}
