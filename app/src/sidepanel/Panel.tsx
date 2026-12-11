// zWork's chat inside Chrome's side panel. It reads and acts on the tab the
// panel belongs to (and any tabs the user adds), through the zWork app running
// on this computer. Anything wider asks first; see sidecar browser_scope.rs.
import { useEffect, useRef, useState, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  ArrowUp,
  Check,
  CheckCircle2,
  ChevronRight,
  Globe,
  ImagePlus,
  Loader2,
  Paperclip,
  Plus,
  Settings2,
  ShieldAlert,
  Square,
  SquarePen,
  X,
  XCircle,
} from "lucide-react";
import { Logo } from "../components/Logo";
import { getIcon } from "../components/ActivityBlocks";
import { AttachmentChip } from "../components/AttachmentChip";
import { ModelPicker } from "../components/ModelPicker";
import { cn } from "../lib/cn";
import { MENU_PANEL } from "../lib/menu";
import { useApp } from "../lib/store";
import { call, clearKey, getKey, pair, post, streamChat, Unpaired } from "./backend";

// shortcut: no @types/chrome in this repo; the panel uses a handful of chrome.* calls.
declare const chrome: any;

/** The tab this panel belongs to, from background.js. None = "Follow me" mode. */
const HOME_TAB = Number(new URLSearchParams(location.search).get("tab")) || null;
const FOLLOW_CHAT_KEY = "zwork.panelChat";
const MODEL_KEY = "zwork.panelModel";
const MAX_CONTEXT_TABS = 12;
const MAX_IMAGE = 5 * 1024 * 1024;
const MAX_TEXT_FILE = 200 * 1024;

type Step = { id: string; label: string; icon?: string; done: boolean };
type File = { id: string; name: string; kind: "image" | "file"; mime: string; size: number; dataUrl?: string; text?: string };
type Msg = { role: "user" | "assistant"; text: string; steps: Step[]; files?: File[] };
type Tab = { id: number; title?: string; url?: string; favIconUrl?: string };
type Saved = { chatId?: string; context?: Tab[] };

export function Panel() {
  const [paired, setPaired] = useState(!!getKey());
  return paired ? <Chat onUnpaired={() => setPaired(false)} /> : <PairScreen onPaired={() => setPaired(true)} />;
}

function PairScreen({ onPaired }: { onPaired: () => void }) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      await pair(code);
      onPaired();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="flex h-screen flex-col items-center justify-center gap-4 bg-paper px-6 text-center text-ink">
      <Logo size={36} />
      <div>
        <h1 className="text-[18px] font-semibold">Connect to zWork</h1>
        <p className="mt-2 text-[13px] leading-relaxed text-ink-muted">
          In the zWork app, open Settings, then Computer access, and click Connect Chrome. Type the code it shows here.
        </p>
      </div>
      <form
        className="flex w-full max-w-[260px] flex-col gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (code.replace(/\D/g, "").length === 6) submit();
        }}
      >
        <input
          autoFocus
          inputMode="numeric"
          autoComplete="one-time-code"
          aria-label="Code from zWork"
          placeholder="123456"
          maxLength={7}
          value={code}
          onChange={(e) => setCode(e.target.value)}
          className="hairline-ring h-11 rounded-xl bg-paper text-center text-[20px] tracking-[0.3em] text-ink outline-none placeholder:text-ink-faint focus:shadow-[0_0_0_1.5px_rgb(var(--accent)/0.45)]"
        />
        <button
          type="submit"
          disabled={busy || code.replace(/\D/g, "").length !== 6}
          className="ring-focus inline-flex h-9 items-center justify-center gap-2 rounded-lg bg-ink px-3 text-[13px] font-medium text-paper transition-opacity hover:opacity-90 disabled:opacity-40"
        >
          {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          Connect
        </button>
        {error && <p className="text-[12.5px] leading-relaxed text-error">{error}</p>}
      </form>
    </div>
  );
}

/** The page next to the chat: the panel's own tab, or in "Follow me" mode whichever tab is showing. */
function useHomeTab(): Tab | null {
  const [tab, setTab] = useState<Tab | null>(null);
  useEffect(() => {
    const read = () =>
      HOME_TAB
        ? chrome.tabs.get(HOME_TAB).then(setTab, () => setTab(null))
        : chrome.tabs.query({ active: true, currentWindow: true }, (t: Tab[]) => setTab(t[0] ?? null));
    read();
    const onUpdated = (id: number, info: { status?: string; title?: string }) => {
      if ((!HOME_TAB || id === HOME_TAB) && (info.status === "complete" || info.title)) read();
    };
    chrome.tabs.onUpdated.addListener(onUpdated);
    if (!HOME_TAB) chrome.tabs.onActivated.addListener(read);
    return () => {
      chrome.tabs.onUpdated.removeListener(onUpdated);
      if (!HOME_TAB) chrome.tabs.onActivated.removeListener(read);
    };
  }, []);
  return tab;
}

// Each tab's panel keeps its own chat for as long as Chrome is open; "Follow me" has one chat.
const saved = {
  async load(): Promise<Saved> {
    if (!HOME_TAB) return { chatId: localStorage.getItem(FOLLOW_CHAT_KEY) ?? undefined };
    const key = `chat:${HOME_TAB}`;
    return (await chrome.storage.session.get(key))[key] ?? {};
  },
  save(s: Saved) {
    if (HOME_TAB) return void chrome.storage.session.set({ [`chat:${HOME_TAB}`]: s });
    if (s.chatId) localStorage.setItem(FOLLOW_CHAT_KEY, s.chatId);
    else localStorage.removeItem(FOLLOW_CHAT_KEY);
  },
};

const isWeb = (url?: string) => !!url && /^https?:/.test(url);
const brief = (t: Tab) => ({ id: t.id, title: (t.title ?? "").slice(0, 120), url: (t.url ?? "").slice(0, 300) });

function pageContext(tab: Tab | null) {
  if (!isWeb(tab?.url)) return undefined;
  return `the web page "${(tab!.title ?? "").slice(0, 80)}" (${tab!.url!.slice(0, 160)}) in their Chrome, next to this chat`;
}

/** Things worth asking about the kind of page that's open. */
function suggestionsFor(url?: string): string[] {
  const u = url ?? "";
  if (/mail\.google\.com|outlook\.(live|office)\.com/.test(u))
    return ["Summarize this email thread", "Draft a polite reply", "List what I need to do from this"];
  if (/docs\.google\.com\/document/.test(u)) return ["Proofread this document", "Summarize this document", "Make this shorter and clearer"];
  if (/docs\.google\.com\/spreadsheets/.test(u)) return ["Explain what this sheet tracks", "Check this sheet for mistakes", "Summarize the totals"];
  if (/docs\.google\.com\/forms|forms\.(office|microsoft)\.com/.test(u)) return ["Help me fill in this form", "What does this form ask for?"];
  if (/calendar\.google\.com/.test(u)) return ["What's on my calendar this week?", "Find a free hour tomorrow"];
  if (/\.pdf($|\?)/i.test(u)) return ["Summarize this PDF", "Pull out the key dates and numbers"];
  if (!isWeb(u)) return ["What can you do in Chrome?"];
  return ["Summarize this page", "List what this page asks me to do", "Turn this page into a short email"];
}

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Working late?" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

async function readFile(f: globalThis.File): Promise<File | string> {
  const base = { id: crypto.randomUUID(), name: f.name || "Pasted image", mime: f.type, size: f.size };
  if (f.type.startsWith("image/")) {
    if (f.size > MAX_IMAGE) return `${f.name} is over 5 MB.`;
    const dataUrl = await new Promise<string>((ok, bad) => {
      const r = new FileReader();
      r.onload = () => ok(r.result as string);
      r.onerror = () => bad(r.error);
      r.readAsDataURL(f);
    });
    return { ...base, kind: "image", dataUrl };
  }
  // shortcut: the panel can't upload to zWork's file store, so it sends text files inline and nothing else.
  if (f.size > MAX_TEXT_FILE) return `${f.name} is too big for the Chrome panel. Attach it in the zWork app instead.`;
  const text = await f.text();
  if (text.includes("\u0000")) return `zWork in Chrome can read pictures and text files. Attach ${f.name} in the zWork app instead.`;
  return { ...base, kind: "file", text };
}

function Chat({ onUnpaired }: { onUnpaired: () => void }) {
  const home = useHomeTab();
  const [context, setContext] = useState<Tab[]>([]);
  const [files, setFiles] = useState<File[]>([]);
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [input, setInput] = useState("");
  const [focused, setFocused] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [menu, setMenu] = useState<"settings" | "add" | null>(null);
  const [gate, setGate] = useState<{ id: string; reason: string } | null>(null);
  const [question, setQuestion] = useState<{ id?: string; text: string; options: string[] } | null>(null);
  const chatRef = useRef<string | null>(null);
  const contextRef = useRef<Tab[]>([]);
  const abortRef = useRef<AbortController | null>(null);
  const endRef = useRef<HTMLDivElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const fail = (e: unknown) => {
    if (e instanceof Unpaired) return onUnpaired();
    if ((e as Error).name !== "AbortError") setError((e as Error).message);
  };

  const remember = (id: string | null, ctx: Tab[]) => {
    chatRef.current = id;
    contextRef.current = ctx;
    setContext(ctx);
    saved.save({ chatId: id ?? undefined, context: ctx });
  };

  // Reopening the panel brings back this tab's chat, and the models zWork has.
  useEffect(() => {
    saved
      .load()
      .then(async (s) => {
        remember(s.chatId ?? null, s.context ?? []);
        if (!s.chatId) return;
        const res = await call(`/api/chats/${s.chatId}`);
        if (!res.ok) return remember(null, s.context ?? []);
        const chat = await res.json();
        setMsgs(
          (chat.messages ?? [])
            .filter((m: any) => m.role === "user" || m.role === "assistant")
            .map((m: any) => ({ role: m.role, text: m.content ?? "", steps: (m.activities ?? []).map((a: Step) => ({ ...a, done: true })) })),
        );
      })
      .catch(fail);
    call("/api/providers")
      .then((r) => (r.ok ? r.json() : null))
      .then((providers) => {
        if (!providers) return;
        const keep = localStorage.getItem(MODEL_KEY);
        const ok = (id: string | null) => !!id && providers.models.some((m: any) => m.id === id && m.configured);
        useApp.setState({ providers, model: ok(keep) ? keep! : providers.default_model });
      })
      .catch(() => {});
    // ModelPicker is the app's own; in Chrome there's no Settings page to send people to,
    // and the router (not the panel) knows the user's plan, so nothing shows as locked here.
    useApp.setState({
      setView: () => setNotice("Models are added in the zWork app: open Settings, then Models."),
      user: { tier: "max" } as any,
    });
    const unsub = useApp.subscribe((s, prev) => {
      if (s.model !== prev.model && s.model) localStorage.setItem(MODEL_KEY, s.model);
    });
    // A context tab that closes leaves the chat.
    const onRemoved = (id: number) => {
      if (contextRef.current.some((t) => t.id === id)) remember(chatRef.current, contextRef.current.filter((t) => t.id !== id));
    };
    chrome.tabs.onRemoved.addListener(onRemoved);
    return () => {
      unsub();
      chrome.tabs.onRemoved.removeListener(onRemoved);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Braces matter: newer Chrome returns a Promise from scrollIntoView, and React would call it as the cleanup.
  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end" });
  }, [msgs, gate, question, status]);

  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => setNotice(""), 6000);
    return () => clearTimeout(t);
  }, [notice]);

  const patchLast = (fn: (m: Msg) => Msg) =>
    setMsgs((all) => (all.length && all[all.length - 1].role === "assistant" ? [...all.slice(0, -1), fn(all[all.length - 1])] : all));

  const onEvent = (ev: any) => {
    switch (ev.type) {
      case "chat":
        if (typeof ev.id === "string" && !ev.id.startsWith("tmp_")) remember(ev.id, contextRef.current);
        break;
      case "status":
        setStatus(ev.text ?? "");
        break;
      case "delta":
        patchLast((m) => ({ ...m, text: m.text + (ev.text ?? "") }));
        break;
      case "activity":
        patchLast((m) => {
          const step = { id: ev.id, label: ev.label, icon: ev.icon, done: !!ev.done };
          const at = m.steps.findIndex((s) => s.id === ev.id);
          return { ...m, steps: at < 0 ? [...m.steps, step] : m.steps.map((s, i) => (i === at ? step : s)) };
        });
        break;
      case "permission":
        if (ev.blocked && ev.gate_id) setGate({ id: ev.gate_id, reason: ev.reason || ev.tool });
        break;
      case "ask_question":
        setQuestion({ id: ev.question_id, text: ev.question, options: ev.options ?? [] });
        break;
      case "error":
        setError(ev.text ?? "Something went wrong.");
        break;
    }
  };

  const send = async (text: string) => {
    text = text.trim();
    if ((!text && !files.length) || busy) return;
    const sent = files;
    const inline = sent
      .filter((f) => f.kind === "file")
      .map((f) => `\n\nAttached file "${f.name}":\n\`\`\`\n${f.text}\n\`\`\``)
      .join("");
    setInput("");
    setFiles([]);
    setError("");
    setStatus("");
    setMsgs((all) => [...all, { role: "user", text, steps: [], files: sent }, { role: "assistant", text: "", steps: [] }]);
    setBusy(true);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    const { model, effort } = useApp.getState();
    try {
      await streamChat(
        {
          chat_id: chatRef.current ?? undefined,
          run_id: crypto.randomUUID(),
          message: (text || "Look at what I attached.") + inline,
          model: model || undefined,
          effort,
          screen_context: pageContext(home),
          browser_scope: home ? { home: brief(home), context: contextRef.current.map(brief) } : undefined,
          attachments: sent
            .filter((f) => f.kind === "image")
            .map((f) => ({ client_id: f.id, name: f.name, path: "", mime: f.mime, kind: "image", size: f.size, data_url: f.dataUrl })),
        },
        onEvent,
        ctrl.signal,
      );
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
      setGate(null);
      setStatus("");
      abortRef.current = null;
    }
  };

  const stop = () => {
    abortRef.current?.abort();
    if (chatRef.current) post(`/api/chats/${chatRef.current}/stop`).catch(() => {});
  };

  const decide = (allow: boolean) => {
    if (!gate || !chatRef.current) return;
    post(`/api/chats/${chatRef.current}/gate/${gate.id}/${allow ? "approve" : "reject"}`).catch(fail);
    setGate(null);
  };

  const answer = (text: string) => {
    if (!question || !chatRef.current) return;
    post(`/api/chats/${chatRef.current}/answer-question`, { answer: text, question_id: question.id }).catch(fail);
    setMsgs((all) => [...all.slice(0, -1), { role: "user", text, steps: [] }, all[all.length - 1]]);
    setQuestion(null);
    setInput("");
  };

  const newChat = () => {
    if (busy) stop();
    remember(null, contextRef.current);
    setMsgs([]);
    setFiles([]);
    setError("");
  };

  const addFiles = async (list: FileList | globalThis.File[]) => {
    for (const f of Array.from(list)) {
      const r = await readFile(f).catch(() => `Couldn't read ${f.name}.`);
      if (typeof r === "string") setNotice(r);
      else setFiles((all) => [...all, r]);
    }
  };

  const toggleTab = (t: Tab) => {
    const on = contextRef.current.some((c) => c.id === t.id);
    if (!on && contextRef.current.length >= MAX_CONTEXT_TABS) return setNotice(`You can add up to ${MAX_CONTEXT_TABS} tabs.`);
    remember(chatRef.current, on ? contextRef.current.filter((c) => c.id !== t.id) : [...contextRef.current, { id: t.id, title: t.title, url: t.url, favIconUrl: t.favIconUrl }]);
  };

  const submit = () => (question ? answer(input.trim()) : send(input));
  const last = msgs[msgs.length - 1];
  const working = busy && !gate && !question && !last?.text;
  const canSend = !!input.trim() || (!question && files.length > 0);

  return (
    <div className="flex h-screen flex-col bg-paper text-ink">
      <header className="relative flex h-11 shrink-0 items-center gap-2 border-b border-line px-3">
        <Logo size={18} />
        <span className="text-[13px] font-semibold">zWork</span>
        <div className="ml-auto flex items-center gap-0.5">
          <IconButton label="New chat" onClick={newChat}>
            <SquarePen className="h-4 w-4" />
          </IconButton>
          <IconButton label="Panel settings" active={menu === "settings"} onClick={() => setMenu(menu === "settings" ? null : "settings")}>
            <Settings2 className="h-4 w-4" />
          </IconButton>
        </div>
        {menu === "settings" && <SettingsMenu onClose={() => setMenu(null)} onUnpair={onUnpaired} />}
      </header>

      <main className="flex-1 overflow-y-auto px-4 py-4">
        {msgs.length === 0 ? (
          <div className="flex min-h-full flex-col justify-end gap-5 pb-2">
            <div>
              <Logo size={28} muted />
              <h1 className="mt-4 text-[22px] font-semibold tracking-tight">{greeting()}</h1>
              <p className="mt-1 text-[13px] leading-relaxed text-ink-muted">
                {isWeb(home?.url) ? "What should I do on this page?" : "Open a web page and I can read it and work in it for you."}
              </p>
            </div>
            <div className="flex flex-col gap-1.5">
              {suggestionsFor(home?.url).map((s) => (
                <button
                  key={s}
                  type="button"
                  onClick={() => send(s)}
                  className="press ring-focus flex items-center justify-between gap-2 rounded-xl border border-line px-3 py-2 text-left text-[13px] text-ink-soft transition-colors hover:bg-state-hover hover:text-ink"
                >
                  {s}
                  <ChevronRight className="h-3.5 w-3.5 shrink-0 text-ink-faint" />
                </button>
              ))}
            </div>
            <p className="text-[11.5px] leading-relaxed text-ink-faint">
              zWork reads and works in {HOME_TAB ? "this tab" : "the tab you're on"} and any tabs you add. It asks before it searches the web,
              opens a tab or goes to another site.
            </p>
          </div>
        ) : (
          <div className="flex flex-col gap-5">
            {msgs.map((m, i) =>
              m.role === "user" ? (
                <div key={i} className="flex w-full flex-col items-end gap-1.5">
                  {!!m.files?.length && (
                    <div className="flex max-w-[85%] flex-wrap justify-end gap-1.5">
                      {m.files.map((f) => (
                        <AttachmentChip key={f.id} name={f.name} kind={f.kind} size={f.size} src={f.dataUrl} />
                      ))}
                    </div>
                  )}
                  {m.text && (
                    <div className="max-w-[85%] whitespace-pre-wrap break-words rounded-[20px] bg-state-selected px-4 py-2.5 text-[14px] leading-[1.6]">
                      {m.text}
                    </div>
                  )}
                </div>
              ) : (
                <AssistantRow key={i} msg={m} live={busy && i === msgs.length - 1} />
              ),
            )}
            {working && <p className="shimmer-text text-[13px] font-medium text-ink-faint">{status || "Working"}</p>}
            {gate && <GateCard reason={gate.reason} onDecide={decide} />}
            {question && (
              <Card>
                <p className="text-[13px] font-medium">{question.text}</p>
                <div className="mt-2.5 flex flex-col gap-1.5">
                  {question.options.map((o) => (
                    <button
                      key={o}
                      type="button"
                      onClick={() => answer(o)}
                      className="ring-focus rounded-xl border border-line bg-paper px-3 py-2 text-left text-[13px] transition-colors hover:bg-state-hover"
                    >
                      {o}
                    </button>
                  ))}
                </div>
              </Card>
            )}
            {error && <p className="text-[13px] leading-relaxed text-error">{error}</p>}
            <div ref={endRef} />
          </div>
        )}
      </main>

      <footer className="relative shrink-0 px-3 pb-3">
        {notice && (
          <p role="status" className="mb-1.5 px-1 text-[12px] leading-relaxed text-ink-muted">
            {notice}
          </p>
        )}
        {menu === "add" && (
          <AddMenu
            home={home}
            context={context}
            onToggle={toggleTab}
            onFiles={() => {
              setMenu(null);
              fileRef.current?.click();
            }}
            onClose={() => setMenu(null)}
          />
        )}
        <div
          className={cn("hairline-ring relative w-full rounded-2xl bg-paper transition-[box-shadow]", focused && "focus-ring")}
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault();
            if (e.dataTransfer.files.length) addFiles(e.dataTransfer.files);
          }}
        >
          <div className="flex flex-wrap gap-1.5 px-2.5 pt-2.5">
            {home && (
              <TabChip tab={home} label={HOME_TAB ? "This tab" : "Current tab"} title={home.title || home.url || "This tab"} />
            )}
            {context.map((t) => (
              <TabChip key={t.id} tab={t} title={t.title || t.url || "Tab"} onRemove={() => toggleTab(t)} />
            ))}
          </div>
          {files.length > 0 && (
            <div className="flex flex-wrap gap-2 px-2.5 pt-2.5">
              {files.map((f) => (
                <AttachmentChip
                  key={f.id}
                  name={f.name}
                  kind={f.kind}
                  size={f.size}
                  src={f.dataUrl}
                  onRemove={() => setFiles((all) => all.filter((x) => x.id !== f.id))}
                />
              ))}
            </div>
          )}
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onFocus={() => setFocused(true)}
            onBlur={() => setFocused(false)}
            onPaste={(e) => {
              const pics = Array.from(e.clipboardData.files).filter((f) => f.type.startsWith("image/"));
              if (pics.length) {
                e.preventDefault();
                addFiles(pics);
              }
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                if (canSend) submit();
              }
            }}
            aria-label="Message zWork"
            placeholder={question ? "Type your answer" : msgs.length ? "Reply to zWork" : "Ask zWork to do something on this page"}
            className="block max-h-40 min-h-[48px] w-full resize-none bg-transparent px-3.5 pt-2.5 text-[14px] leading-[1.5] text-ink outline-none placeholder:text-ink-faint"
          />
          <div className="flex items-center gap-1 px-2 pb-2 [container-type:inline-size]">
            <IconButton label="Add tabs, pictures or files" active={menu === "add"} onClick={() => setMenu(menu === "add" ? null : "add")}>
              <Plus className="h-[18px] w-[18px]" />
            </IconButton>
            <div className="ml-auto flex min-w-0 items-center gap-1">
              {/* Its menu hangs off the composer, not the button, so it fits a narrow panel. */}
              <div className="min-w-0 [&>div]:static">
                <ModelPicker />
              </div>
              <button
                type="button"
                onClick={busy && !question ? stop : submit}
                disabled={!(busy && !question) && !canSend}
                aria-label={busy && !question ? "Stop" : "Send"}
                className="press ring-focus inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-ink text-paper transition-opacity hover:opacity-90 disabled:opacity-30"
              >
                {busy && !question ? <Square className="h-3 w-3 fill-current" /> : <ArrowUp className="h-4 w-4" />}
              </button>
            </div>
          </div>
        </div>
        <input
          ref={fileRef}
          type="file"
          multiple
          hidden
          accept="image/*,.txt,.md,.csv,.tsv,.json,.html,.xml,.log"
          onChange={(e) => {
            if (e.target.files) addFiles(e.target.files);
            e.target.value = "";
          }}
        />
      </footer>
    </div>
  );
}

function IconButton({ label, active, onClick, children }: { label: string; active?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      data-menu-toggle={active === undefined ? undefined : ""}
      onClick={onClick}
      aria-label={label}
      title={label}
      className={cn(
        "press ring-focus inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-ink-muted transition-colors hover:bg-state-hover hover:text-ink",
        active && "bg-ink/5 text-ink",
      )}
    >
      {children}
    </button>
  );
}

function Favicon({ tab }: { tab: Tab }) {
  return tab.favIconUrl && /^https?:|^data:/.test(tab.favIconUrl) ? (
    <img src={tab.favIconUrl} alt="" className="h-3.5 w-3.5 shrink-0 rounded-sm" />
  ) : (
    <Globe className="h-3.5 w-3.5 shrink-0 text-ink-faint" />
  );
}

function TabChip({ tab, label, title, onRemove }: { tab: Tab; label?: string; title: string; onRemove?: () => void }) {
  return (
    <span
      title={tab.url}
      className="inline-flex h-7 max-w-full items-center gap-1.5 rounded-lg border border-line bg-paper-raised pl-2 pr-1.5 text-[12px] text-ink-soft"
    >
      <Favicon tab={tab} />
      {label && <span className="shrink-0 font-medium text-ink">{label}</span>}
      <span className={cn("truncate", label ? "max-w-[140px] text-ink-faint" : "max-w-[160px]")}>{title}</span>
      {onRemove && (
        <button
          type="button"
          onClick={onRemove}
          aria-label={`Remove ${title}`}
          className="press ring-focus -mr-0.5 inline-flex h-5 w-5 items-center justify-center rounded text-ink-faint hover:bg-state-hover hover:text-ink"
        >
          <X className="h-3 w-3" />
        </button>
      )}
    </span>
  );
}

function useDismiss(onClose: () => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const down = (e: MouseEvent) => {
      // The buttons that open a menu toggle it themselves.
      if (!ref.current?.contains(e.target as Node) && !(e.target as Element).closest?.("[data-menu-toggle]")) onClose();
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", down);
      document.removeEventListener("keydown", esc);
    };
  }, [onClose]);
  return ref;
}

/** "+" in the composer: add other tabs for zWork to read, or a picture or file. */
function AddMenu({
  home,
  context,
  onToggle,
  onFiles,
  onClose,
}: {
  home: Tab | null;
  context: Tab[];
  onToggle: (t: Tab) => void;
  onFiles: () => void;
  onClose: () => void;
}) {
  const ref = useDismiss(onClose);
  const [tabs, setTabs] = useState<Tab[]>([]);
  useEffect(() => {
    chrome.tabs.query({ currentWindow: true }, (all: Tab[]) => setTabs(all.filter((t) => t.id !== home?.id && isWeb(t.url))));
  }, [home?.id]);
  return (
    <div ref={ref} className={cn(MENU_PANEL, "bottom-[calc(100%-4px)] left-3 right-3 max-h-[60vh] origin-bottom")}>
      <button
        type="button"
        onClick={onFiles}
        className="press flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-ink hover:bg-ink/5"
      >
        <ImagePlus className="h-4 w-4 text-ink-muted" />
        Add a picture or file
        <Paperclip className="ml-auto h-3.5 w-3.5 text-ink-faint" />
      </button>
      <div className="mt-1 border-t border-line px-2.5 pb-1 pt-2.5 text-[12px] font-medium text-ink-muted">Add tabs</div>
      <p className="px-2.5 pb-1.5 text-[11px] leading-4 text-ink-faint">zWork can read and use the tabs you add without asking.</p>
      {tabs.length === 0 && <p className="px-2.5 py-2 text-[12px] text-ink-muted">No other web pages are open in this window.</p>}
      {tabs.map((t) => {
        const on = context.some((c) => c.id === t.id);
        return (
          <button
            key={t.id}
            type="button"
            role="menuitemcheckbox"
            aria-checked={on}
            onClick={() => onToggle(t)}
            className={cn("press flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left hover:bg-ink/5", on && "bg-ink/5")}
          >
            <Favicon tab={t} />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[12.5px] text-ink">{t.title || t.url}</span>
              <span className="block truncate text-[11px] text-ink-faint">{t.url?.replace(/^https?:\/\/(www\.)?/, "")}</span>
            </span>
            {on && <Check className="h-3.5 w-3.5 shrink-0 text-ink" />}
          </button>
        );
      })}
    </div>
  );
}

/** Where the panel stays, and the keyboard shortcut that opens it. */
function SettingsMenu({ onClose, onUnpair }: { onClose: () => void; onUnpair: () => void }) {
  const ref = useDismiss(onClose);
  const [mode, setMode] = useState<"stay" | "follow">(HOME_TAB ? "stay" : "follow");
  const [shortcut, setShortcut] = useState<string | null>(null);
  useEffect(() => {
    chrome.storage.local.get("panelMode").then((s: any) => setMode(s.panelMode === "follow" ? "follow" : "stay"));
    chrome.commands.getAll().then((all: { name: string; shortcut?: string }[]) =>
      setShortcut(all.find((c) => c.name === "_execute_action")?.shortcut || ""),
    );
  }, []);
  const choose = (m: "stay" | "follow") => {
    setMode(m);
    chrome.storage.local.set({ panelMode: m });
  };
  const changed = mode !== (HOME_TAB ? "stay" : "follow");
  return (
    <div ref={ref} className={cn(MENU_PANEL, "right-2 top-[calc(100%+4px)] w-[280px] origin-top-right p-3")}>
      <div className="text-[12px] font-medium text-ink-muted">zWork stays</div>
      <div role="radiogroup" aria-label="Where zWork stays" className="mt-1.5 grid grid-cols-2 gap-0.5 rounded-lg bg-paper-sunken p-0.5">
        {(
          [
            ["stay", "On this tab"],
            ["follow", "With me"],
          ] as const
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="radio"
            aria-checked={mode === id}
            onClick={() => choose(id)}
            className={cn(
              "press rounded-md py-1 text-[12px] font-medium transition-colors",
              mode === id ? "bg-paper text-ink shadow-sm" : "text-ink-muted hover:text-ink",
            )}
          >
            {label}
          </button>
        ))}
      </div>
      <p className="mt-1.5 text-[11px] leading-4 text-ink-faint">
        {mode === "stay"
          ? "Each tab gets its own zWork and chat. Switch tabs and it waits on the one you left."
          : "One zWork follows you from tab to tab and works on whichever one is showing."}
        {changed && " Takes effect the next time you open zWork."}
      </p>

      <div className="mt-3 border-t border-line pt-3 text-[12px] font-medium text-ink-muted">Keyboard shortcut</div>
      <div className="mt-1.5 flex items-center gap-2">
        {shortcut ? (
          <kbd className="rounded-md border border-line bg-paper-sunken px-1.5 py-0.5 font-sans text-[12px] text-ink">{shortcut}</kbd>
        ) : (
          <span className="text-[12px] text-ink-muted">{shortcut === null ? "" : "None set"}</span>
        )}
        <button
          type="button"
          onClick={() => chrome.tabs.create({ url: "chrome://extensions/shortcuts" })}
          className="press ring-focus ml-auto h-7 rounded-lg border border-line bg-paper px-2.5 text-[12px] text-ink hover:bg-paper-sunken"
        >
          Change
        </button>
      </div>
      <p className="mt-1.5 text-[11px] leading-4 text-ink-faint">Opens zWork next to the page you're on.</p>

      <div className="mt-3 border-t border-line pt-2">
        <button
          type="button"
          onClick={() => {
            clearKey();
            onUnpair();
          }}
          className="press ring-focus h-7 rounded-lg px-1 text-[12px] text-ink-muted hover:text-ink"
        >
          Disconnect from zWork
        </button>
      </div>
    </div>
  );
}

function AssistantRow({ msg, live }: { msg: Msg; live: boolean }) {
  const [open, setOpen] = useState(false);
  // While working the steps show; once the answer is in they fold into one line.
  const folded = !live && msg.text && msg.steps.length > 0;
  if (!msg.text && !msg.steps.length) return null;
  return (
    <div className="flex w-full flex-col gap-2">
      {msg.steps.length > 0 &&
        (folded && !open ? (
          <button
            type="button"
            onClick={() => setOpen(true)}
            className="ring-focus inline-flex items-center gap-1 self-start rounded-md text-[12.5px] text-ink-faint hover:text-ink-muted"
          >
            <ChevronRight className="h-3.5 w-3.5" />
            {msg.steps.length === 1 ? "1 step" : `${msg.steps.length} steps`}
          </button>
        ) : (
          <ul className="flex flex-col gap-1">
            {msg.steps.map((s) => {
              const Icon = getIcon(s.icon ?? s.label);
              return (
                <li key={s.id} className="flex items-center gap-2 text-[12.5px] text-ink-muted">
                  {s.done ? <Icon className="h-3.5 w-3.5 shrink-0 text-ink-faint" /> : <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-ink-faint" />}
                  <span className="truncate">{s.label}</span>
                </li>
              );
            })}
          </ul>
        ))}
      {msg.text && <Markdown text={msg.text} />}
    </div>
  );
}

function GateCard({ reason, onDecide }: { reason: string; onDecide: (allow: boolean) => void }) {
  return (
    <Card>
      <div className="flex items-start gap-2.5">
        <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-warning" />
        <div>
          <p className="text-[13px] font-medium">zWork needs your OK</p>
          {reason && <p className="mt-1 whitespace-pre-wrap text-[12px] leading-relaxed text-ink-muted">{reason}</p>}
        </div>
      </div>
      <div className="mt-3 flex flex-col gap-1.5">
        <button
          type="button"
          onClick={() => onDecide(true)}
          className="ring-focus flex items-center gap-2.5 rounded-xl border border-success/30 bg-success/10 px-3 py-2 text-left text-[13px] font-medium transition-colors hover:bg-success/20"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-success" />
          Allow
        </button>
        <button
          type="button"
          onClick={() => onDecide(false)}
          className="ring-focus flex items-center gap-2.5 rounded-xl border border-error/30 bg-error/5 px-3 py-2 text-left text-[13px] font-medium transition-colors hover:bg-error/10"
        >
          <XCircle className="h-4 w-4 shrink-0 text-error" />
          Don't allow
        </button>
      </div>
    </Card>
  );
}

const Card = ({ children }: { children: ReactNode }) => (
  <div className="rounded-2xl border border-line bg-paper-raised p-3">{children}</div>
);

// The app's AssistantMarkdown pulls in the whole app store; this is its look without that.
function Markdown({ text }: { text: string }) {
  return (
    <div className="min-w-0 text-[14px] leading-[1.7] text-ink [overflow-wrap:anywhere]">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          p: ({ children }) => <p className="mb-3 last:mb-0">{children}</p>,
          h1: ({ children }) => <h1 className="mb-2 mt-4 text-[1.15em] font-bold first:mt-0">{children}</h1>,
          h2: ({ children }) => <h2 className="mb-2 mt-4 text-[1.08em] font-semibold first:mt-0">{children}</h2>,
          h3: ({ children }) => <h3 className="mb-1.5 mt-4 font-semibold first:mt-0">{children}</h3>,
          ul: ({ children }) => <ul className="mb-3 list-disc space-y-1 pl-5 marker:text-ink-faint">{children}</ul>,
          ol: ({ children }) => <ol className="mb-3 list-decimal space-y-1 pl-5 marker:text-ink-faint">{children}</ol>,
          strong: ({ children }) => <strong className="font-semibold">{children}</strong>,
          blockquote: ({ children }) => <blockquote className="my-2 border-l-2 border-line-strong pl-3 italic text-ink-muted">{children}</blockquote>,
          hr: () => <hr className="my-4 border-line" />,
          a: ({ href, children }) => (
            <a href={href} target="_blank" rel="noreferrer" className="underline underline-offset-2 hover:opacity-70">
              {children}
            </a>
          ),
          code: ({ children }) => <code className="rounded bg-paper-sunken px-1 py-0.5 font-mono text-[0.87em]">{children}</code>,
          pre: ({ children }) => <pre className="my-2 overflow-x-auto rounded-xl bg-paper-sunken p-3 text-[12.5px] [&>code]:bg-transparent [&>code]:p-0">{children}</pre>,
          table: ({ children }) => (
            <div className="my-2 overflow-x-auto">
              <table className="w-full border-collapse text-[0.87em]">{children}</table>
            </div>
          ),
          th: ({ children }) => <th className="border border-line bg-ink/5 px-2 py-1 text-left font-semibold">{children}</th>,
          td: ({ children }) => <td className="border border-line px-2 py-1">{children}</td>,
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
}
