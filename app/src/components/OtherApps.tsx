import { useEffect, useState } from "react";
import { api, IS_WEB, type OtherApp, type OtherAppModel } from "../lib/api";
import { useApp } from "../lib/store";
import { Select, Switch } from "./page/Page";

/**
 * Settings → Models: AI apps already on this computer that can answer chats.
 * Renders nothing for people who have none.
 */
export function OtherApps() {
  const [apps, setApps] = useState<OtherApp[]>([]);
  useEffect(() => {
    if (IS_WEB) return;
    api.otherApps().then((r) => setApps(r.apps)).catch(() => {});
  }, []);
  return (
    <>
      {apps.filter((a) => a.installed || a.on).map((a) => (
        <AppCard key={a.id} app={a} onChange={setApps} />
      ))}
    </>
  );
}

function AppCard({ app, onChange }: { app: OtherApp; onChange: (apps: OtherApp[]) => void }) {
  const refreshProviders = useApp((s) => s.refreshProviders);
  const [models, setModels] = useState<OtherAppModel[] | "loading" | "failed">("loading");
  const [error, setError] = useState("");
  const ready = app.on && app.installed;

  useEffect(() => {
    if (!ready) return;
    let live = true;
    setModels("loading");
    api
      .otherAppModels(app.id)
      .then((r) => live && setModels(r.models))
      .catch(() => live && setModels("failed"));
    return () => { live = false; };
  }, [ready, app.id]);

  const save = async (patch: { on?: boolean; model?: string }) => {
    setError("");
    try {
      onChange((await api.setOtherApp(app.id, patch)).apps);
      await refreshProviders();
    } catch {
      setError("That wasn't saved. Try again.");
    }
  };

  const list = Array.isArray(models) ? models : [];
  const from = [...new Set(list.map((m) => m.from))];

  return (
    <section aria-label={`Use ${app.name}`} className="rounded-2xl border border-line bg-paper-raised p-4">
      <div className="flex items-center justify-between gap-4">
        <h3 className="text-[14px] font-semibold text-ink">Use {app.name}</h3>
        <Switch checked={app.on} onChange={() => void save({ on: !app.on })} label={`Use ${app.name}`} />
      </div>
      <p className="mt-1 text-[13px] leading-5 text-ink-muted">
        {app.on && !app.installed
          ? `zWork can't find ${app.name} on this computer any more. Install it again, or switch this off.`
          : `Let the ${app.name} on this computer answer your chats. It uses its own account, which zWork never sees, and none of your zWork allowance.`}
      </p>
      {error && <p role="alert" className="mt-2 text-[12px] text-error">{error}</p>}

      {ready && (
        <>
          <div className="mt-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
            <span className="text-[13px] text-ink">Model</span>
            <Select label={`${app.name} model`} value={app.model} onChange={(model) => void save({ model })}>
              <option value="" className="bg-paper text-ink">Same as in {app.name}</option>
              {/* The saved one stays visible while the list loads, or when the app dropped it. */}
              {app.model && !list.some((m) => m.id === app.model) && (
                <option value={app.model} className="bg-paper text-ink">{app.model}</option>
              )}
              {from.map((group) => (
                <optgroup key={group} label={group} className="bg-paper text-ink">
                  {list.filter((m) => m.from === group).map((m) => (
                    <option key={m.id} value={m.id} className="bg-paper text-ink">{m.name}</option>
                  ))}
                </optgroup>
              ))}
            </Select>
          </div>
          {models === "failed" && (
            <p className="mt-2 text-[12px] text-ink-muted">
              {app.name} didn't list its models. You can still use the one it's set to.
            </p>
          )}
          <p className="mt-3 border-t border-line-soft pt-3 text-[12px] leading-5 text-ink-muted">
            Pick {app.name} under the message box to use it. It asks before changing your own files, and it works with
            its own tools: your connected apps, memory and scheduled jobs stay with zWork's models.
          </p>
        </>
      )}
    </section>
  );
}
