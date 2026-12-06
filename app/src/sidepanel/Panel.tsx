// zWork's chat inside Chrome's side panel. It reads and acts on the tab the
// user has open, through the zWork app running on this computer.
import { useEffect, useRef, useState, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ArrowUp, CheckCircle2, ChevronRight, Loader2, ShieldAlert, Square, SquarePen, XCircle } from "lucide-react";
import { Logo } from "../components/Logo";
import { getIcon } from "../components/ActivityBlocks";
import { call, getKey, pair, post, streamChat, Unpaired } from "./backend";

// shortcut: no @types/chrome in this repo; the panel uses three chrome.tabs calls.
declare const chrome: any;

const CHAT_KEY = "zwork.panelChat";
const SUGGESTIONS = ["Summarize this page", "List what this page asks me to do", "Turn this page into a short email"];

type Step = { id: string; label: string; icon?: string; done: boolean };
type Msg = { role: "user" | "assistant"; text: string; steps: Step[] };
type Tab = { id?: number; title?: string; url?: string; favIconUrl?: string };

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

function useActiveTab(): Tab | null {
  const [tab, setTab] = useState<Tab | null>(null);
  useEffect(() => {
    const read = () => chrome.tabs.query({ active: true, currentWindow: true }, (t: Tab[]) => setTab(t[0] ?? null));
    read();
    const onUpdated = (_id: number, info: { status?: string; title?: string }) => {
      if (info.status === "complete" || info.title) read();
    };
    chrome.tabs.onActivated.addListener(read);
    chrome.tabs.onUpdated.addListener(onUpdated);
    return () => {
      chrome.tabs.onActivated.removeListener(read);
      chrome.tabs.onUpdated.removeListener(onUpdated);
    };
  }, []);
  return tab;
}

function pageContext(tab: Tab | null) {
  if (!tab?.url || !/^https?:/.test(tab.url)) return undefined;
  const title = (tab.title ?? "").slice(0, 80);
  return `the web page "${title}" (${tab.url.slice(0, 160)}) in their Chrome, next to this chat. It is the active tab, so browser_snapshot reads it and browser_click/browser_type act on it`;
}

function Chat({ onUnpaired }: { onUnpaired: () => void }) {
  const tab = useActiveTab();
  const [chatId, setChatId] = useState<string | null>(() => localStorage.getItem(CHAT_KEY));
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [gate, setGate] = useState<{ id: string; reason: string } | null>(null);
  const [question, setQuestion] = useState<{ id?: string; text: string; options: string[] } | null>(null);
  const chatRef = useRef(chatId);
  const abortRef = useRef<AbortController | null>(null);
  const endRef = useRef<HTMLDivElement>(null);

  const fail = (e: unknown) => {
    if (e instanceof Unpaired) return onUnpaired();
    if ((e as Error).name !== "AbortError") setError((e as Error).message);
  };

  const keepChat = (id: string | null) => {
    chatRef.current = id;
    setChatId(id);
    if (id) localStorage.setItem(CHAT_KEY, id);
    else localStorage.removeItem(CHAT_KEY);
  };

  // Reopening the panel brings back the last chat.
  useEffect(() => {
    if (!chatId) return;
    call(`/api/chats/${chatId}`)
      .then(async (res) => {
        if (!res.ok) return keepChat(null);
        const chat = await res.json();
        setMsgs(
          (chat.messages ?? [])
            .filter((m: any) => m.role === "user" || m.role === "assistant")
            .map((m: any) => ({ role: m.role, text: m.content ?? "", steps: (m.activities ?? []).map((a: Step) => ({ ...a, done: true })) })),
        );
      })
      .catch(fail);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Braces matter: newer Chrome returns a Promise from scrollIntoView, and React would call it as the cleanup.
  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end" });
  }, [msgs, gate, question, status]);

  const patchLast = (fn: (m: Msg) => Msg) =>
    setMsgs((all) => (all.length && all[all.length - 1].role === "assistant" ? [...all.slice(0, -1), fn(all[all.length - 1])] : all));

  const onEvent = (ev: any) => {
    switch (ev.type) {
      case "chat":
        if (typeof ev.id === "string" && !ev.id.startsWith("tmp_")) keepChat(ev.id);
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
    if (!text || busy) return;
    setInput("");
    setError("");
    setStatus("");
    setMsgs((all) => [...all, { role: "user", text, steps: [] }, { role: "assistant", text: "", steps: [] }]);
    setBusy(true);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    try {
      await streamChat(
        { chat_id: chatRef.current ?? undefined, run_id: crypto.randomUUID(), message: text, screen_context: pageContext(tab) },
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
    keepChat(null);
    setMsgs([]);
    setError("");
  };

  const submit = () => (question ? answer(input.trim()) : send(input));
  const last = msgs[msgs.length - 1];
  const working = busy && !gate && !question && !(last?.text);

  return (
    <div className="flex h-screen flex-col bg-paper text-ink">
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-line px-3">
        <Logo size={18} />
        <span className="text-[13px] font-semibold">zWork</span>
        <button
          type="button"
          onClick={newChat}
          aria-label="New chat"
          title="New chat"
          className="ring-focus ml-auto inline-flex h-8 w-8 items-center justify-center rounded-lg text-ink-muted transition-colors hover:bg-state-hover hover:text-ink"
        >
          <SquarePen className="h-4 w-4" />
        </button>
      </header>

      <main className="flex-1 overflow-y-auto px-4 py-4">
        {msgs.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <Logo size={28} muted />
            <p className="text-[15px] text-ink">What should I do on this page?</p>
            <div className="flex w-full flex-col gap-1.5">
              {SUGGESTIONS.map((s) => (
                <button
                  key={s}
                  type="button"
                  onClick={() => send(s)}
                  className="ring-focus rounded-xl border border-line px-3 py-2 text-left text-[13px] text-ink-muted transition-colors hover:bg-state-hover hover:text-ink"
                >
                  {s}
                </button>
              ))}
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-5">
            {msgs.map((m, i) =>
              m.role === "user" ? (
                <div key={i} className="flex w-full justify-end">
                  <div className="max-w-[85%] whitespace-pre-wrap break-words rounded-[20px] bg-state-selected px-4 py-2.5 text-[14px] leading-[1.6]">
                    {m.text}
                  </div>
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

      <footer className="shrink-0 px-3 pb-3">
        {tab?.title && (
          <div className="mb-1.5 flex items-center gap-1.5 px-1 text-[12px] text-ink-muted" title={tab.url}>
            {tab.favIconUrl && /^https?:|^data:/.test(tab.favIconUrl) && (
              <img src={tab.favIconUrl} alt="" className="h-3.5 w-3.5 shrink-0 rounded-sm" />
            )}
            <span className="truncate">{tab.title}</span>
          </div>
        )}
        <div className="hairline-ring group relative w-full rounded-2xl bg-paper focus-within:shadow-[0_0_0_1.5px_rgb(var(--accent)/0.45)]">
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                submit();
              }
            }}
            aria-label="Message zWork"
            placeholder={question ? "Type your answer" : "Ask zWork to do something on this page"}
            className="block max-h-40 min-h-[56px] w-full resize-none bg-transparent px-3.5 pb-11 pt-3 text-[14px] leading-[1.5] text-ink outline-none placeholder:text-ink-faint"
          />
          <button
            type="button"
            onClick={busy && !question ? stop : submit}
            disabled={!(busy && !question) && !input.trim()}
            aria-label={busy && !question ? "Stop" : "Send"}
            className="ring-focus absolute bottom-2 right-2 inline-flex h-8 w-8 items-center justify-center rounded-full bg-ink text-paper transition-opacity hover:opacity-90 disabled:opacity-30"
          >
            {busy && !question ? <Square className="h-3 w-3 fill-current" /> : <ArrowUp className="h-4 w-4" />}
          </button>
        </div>
      </footer>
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
    <div className="text-[14px] leading-[1.7] text-ink">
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
