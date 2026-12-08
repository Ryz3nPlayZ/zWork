import { useCallback, useEffect, useState } from "react";
import { api, IS_WEB, type ChatGptPlanStatus } from "./api";
import { useApp } from "./store";
import { openReleaseUrl as openExternal } from "./update";

/** State and actions for "Use your ChatGPT subscription". */
export function useChatGptPlan() {
  const [status, setStatus] = useState<ChatGptPlanStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const refreshProviders = useApp((s) => s.refreshProviders);

  const load = useCallback(async () => {
    try {
      setStatus(await api.chatGptPlan());
    } catch {
      // Keep what we had: the card stays hidden until the backend answers.
    }
  }, []);

  useEffect(() => {
    if (!IS_WEB) void load();
  }, [load]);

  // The sign-in finishes in the browser, so watch for it.
  const signingIn = status?.state === "signing_in";
  useEffect(() => {
    if (!signingIn) return;
    const timer = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(timer);
  }, [signingIn, load]);

  // Connecting or disconnecting changes the model list.
  const models = status?.models ?? 0;
  useEffect(() => {
    if (status) void refreshProviders();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status?.state, models]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await action();
      await load();
    } catch {
      setError("That didn't work. Try again.");
    } finally {
      setBusy(false);
    }
  };

  return {
    status,
    busy,
    error: error || status?.error || "",
    connect: () => run(async () => openExternal((await api.chatGptSignIn()).url)),
    disconnect: () => run(async () => void (await api.chatGptSignOut())),
    manageUsage: () => void openExternal("https://chatgpt.com/settings/usage"),
  };
}
