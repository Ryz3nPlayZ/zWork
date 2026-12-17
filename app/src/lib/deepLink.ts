/**
 * zwork:// links. The website's "Open in zWork" button sends a group-chat invite
 * as zwork://join/<code>#k=<key>; the app shows it as the usual
 * https://tryzwork.app/join/... link so it reads the same as one pasted in.
 */
export function inviteFromDeepLink(url: string): string | null {
  const m = /^zwork:\/\/join\/([A-Za-z0-9_-]{1,128})\/?(#\S*)?$/i.exec(url.trim());
  return m ? `https://tryzwork.app/join/${m[1]}${m[2] ?? ""}` : null;
}
