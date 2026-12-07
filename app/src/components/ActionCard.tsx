// A button the agent puts under its reply for a step only the person can take
// (THE-83): connect an app, or open a page of Settings. The press is saved on
// the card, so it reads the same after a reload, and a finished connect sends
// the agent a message so it carries on with what was asked.
import { useState, type ReactNode } from "react";
import { Check, Loader2, Plug, Settings2 } from "lucide-react";
import { api } from "../lib/api";
import {
  appLogoUrl,
  continuationText,
  friendlyConnectError,
  waitForConnection,
  type ActionCardData,
  type CardAnswer,
  type ConnectCard,
  type SettingsCard,
} from "../lib/cards";
import { useApp, type SettingsSection } from "../lib/store";
import { AppBrandLogo, hasBrandLogo } from "./BrandLogos";
import { Button } from "./page/Page";

const IS_TAURI = typeof window !== "undefined" && !!(window as any).__TAURI_INTERNALS__;

async function openExternal(url: string) {
  if (IS_TAURI) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("open_external", { url });
  } else {
    window.open(url, "_blank", "noopener");
  }
}

/** Resolves once the chat's reply has finished, so a saved answer isn't overwritten by the run. */
function whenIdle(chatId: string): Promise<void> {
  return new Promise((resolve) => {
    if (!useApp.getState().chats[chatId]?.working) return resolve();
    const stop = useApp.subscribe((s) => {
      if (!s.chats[chatId]?.working) {
        stop();
        resolve();
      }
    });
  });
}

/** Show the press at once, then save it on the card once the chat is free. */
async function saveAnswer(chatId: string, cardId: string, answer: CardAnswer) {
  useApp.getState().markCardAnswer(chatId, cardId, answer);
  await whenIdle(chatId);
  for (let i = 0; i < 5; i++) {
    const r = await api.answerCard(chatId, cardId, answer).catch(() => null);
    if (!r || r.success || r.error !== "busy") return;
    await new Promise((ok) => setTimeout(ok, 1500));
  }
}

export function ActionCard({ card, chatId }: { card: ActionCardData; chatId: string }) {
  return card.kind === "connect" ? <ConnectAppCard card={card} chatId={chatId} /> : <OpenSettingsCard card={card} chatId={chatId} />;
}

/** The card's frame: a row on a raised surface, sized like the picture card. */
function CardRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div
      role="group"
      aria-label={label}
      className="mt-3 flex w-full max-w-[440px] items-center gap-3 rounded-2xl border border-line bg-paper-raised p-2"
    >
      {children}
    </div>
  );
}

function AppLogo({ app, name }: { app: string; name: string }) {
  const [broken, setBroken] = useState(false);
  return (
    <div className="flex h-9 w-9 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-line bg-paper text-ink">
      {hasBrandLogo(app) ? (
        <AppBrandLogo appId={app} size={18} />
      ) : !broken ? (
        <img src={appLogoUrl(app)} alt="" width={18} height={18} className="h-[18px] w-[18px] object-contain" onError={() => setBroken(true)} />
      ) : (
        <span className="text-[13px] font-semibold text-ink-muted">{name.slice(0, 1).toUpperCase() || <Plug size={14} />}</span>
      )}
    </div>
  );
}

function ConnectAppCard({ card, chatId }: { card: ConnectCard; chatId: string }) {
  const send = useApp((s) => s.send);
  const refreshComposio = useApp((s) => s.refreshComposio);
  const [phase, setPhase] = useState<"idle" | "opening" | "waiting">("idle");
  const [note, setNote] = useState<string | null>(null);
  const done = card.answer === "connected";

  const connect = async () => {
    setNote(null);
    setPhase("opening");
    try {
      const { url } = await api.composioConnect(card.app);
      await openExternal(url);
    } catch (e) {
      setPhase("idle");
      setNote(friendlyConnectError(e instanceof Error ? e.message : String(e)));
      return;
    }
    setPhase("waiting");
    // Keeps going if the card leaves the screen, so a finished sign-in still counts.
    const ok = await waitForConnection(card.app, () => api.composioAccounts().then((r) => r.accounts));
    setPhase("idle");
    if (!ok) {
      setNote(`${card.name} didn't finish connecting. Press Connect to try again.`);
      return;
    }
    void refreshComposio();
    useApp.getState().markCardAnswer(chatId, card.id, "connected");
    await whenIdle(chatId);
    // Tell the agent in the chat it asked from; elsewhere, just save the answer.
    if (useApp.getState().activeChatId === chatId) {
      void send(continuationText(card), { cardAnswer: { cardId: card.id, value: "connected" } });
    } else {
      void saveAnswer(chatId, card.id, "connected");
    }
  };

  const busy = phase !== "idle";
  const status = done
    ? "Connected"
    : phase === "waiting"
      ? "Finish signing in, then come back here."
      : card.answer === "dismissed"
        ? "Not connected"
        : "Not connected yet";

  return (
    <div>
      <CardRow label={`Connect ${card.name}`}>
        <AppLogo app={card.app} name={card.name} />
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13.5px] font-medium text-ink" title={card.name}>
            {card.name}
          </div>
          <div className="flex items-center gap-1 truncate text-[12px] text-ink-muted" aria-live="polite">
            {done && <Check className="h-3.5 w-3.5 shrink-0 text-success" aria-hidden="true" />}
            <span className="truncate">{status}</span>
          </div>
        </div>
        {!done && (
          <div className="flex shrink-0 items-center gap-1">
            {!card.answer && !busy && (
              <Button onClick={() => void saveAnswer(chatId, card.id, "dismissed")}>Not now</Button>
            )}
            <Button
              variant="primary"
              disabled={busy}
              onClick={() => void connect()}
              icon={busy ? <Loader2 className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : undefined}
            >
              {busy ? "Connecting" : `Connect ${card.name}`}
            </Button>
          </div>
        )}
      </CardRow>
      {note && (
        <p role="alert" className="mt-1.5 max-w-[440px] px-1 text-[12px] text-ink-muted">
          {note}
        </p>
      )}
    </div>
  );
}

function OpenSettingsCard({ card, chatId }: { card: SettingsCard; chatId: string }) {
  const openSettings = useApp((s) => s.openSettings);
  const setView = useApp((s) => s.setView);
  const toConnectors = card.section === "connectors";
  const place = toConnectors ? "Connectors" : `Settings › ${card.name}`;

  const open = () => {
    if (toConnectors) setView("connectors");
    else openSettings(card.section as SettingsSection);
    if (card.answer !== "opened") void saveAnswer(chatId, card.id, "opened");
  };

  return (
    <CardRow label={`Open ${place}`}>
      <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-line bg-paper text-ink">
        <Settings2 className="h-[18px] w-[18px]" aria-hidden="true" />
      </div>
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13.5px] font-medium text-ink">{place}</div>
        <div className="truncate text-[12px] text-ink-muted">{card.answer === "opened" ? "Opened" : "Opens in zWork"}</div>
      </div>
      <Button variant={card.answer === "opened" ? "secondary" : "primary"} onClick={open}>
        Open
      </Button>
    </CardRow>
  );
}
