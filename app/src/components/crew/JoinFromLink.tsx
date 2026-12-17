import { useEffect, useState } from "react";
import { IS_WEB } from "../../lib/api";
import { inviteFromDeepLink } from "../../lib/deepLink";
import { IS_TAURI } from "../../lib/platform";
import { JoinGroupDialog } from "./JoinGroupDialog";

/**
 * An invite opened from the website ("Open in zWork") lands here: the Join
 * dialog opens with the link filled in, and nothing joins until the person
 * presses Join.
 */
export function JoinFromLink() {
  const [link, setLink] = useState<string | null>(null);

  useEffect(() => {
    if (!IS_TAURI || IS_WEB) return;
    let off: (() => void) | undefined;
    let gone = false;
    // The app keeps the newest link until it's taken, so a link that arrived
    // before this screen (a cold start, or before sign-in) still opens.
    const take = async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      const url = await invoke<string | null>("take_deep_link").catch(() => null);
      const invite = url ? inviteFromDeepLink(url) : null;
      if (invite && !gone) setLink(invite);
    };
    void import("@tauri-apps/api/event")
      .then(({ listen }) => listen("deep-link", () => void take()))
      .then((unlisten) => (gone ? unlisten() : (off = unlisten)))
      .catch(() => {});
    void take();
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  // Each dialog clears only its own link, so a join still finishing can't close a newer invite.
  return link ? <JoinGroupDialog key={link} initialLink={link} onClose={() => setLink((l) => (l === link ? null : l))} /> : null;
}
