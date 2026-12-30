import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  AudioLines,
  BarChart3,
  BookOpen,
  Bot,
  Brain,
  ChartLine,
  Clock,
  CornerDownLeft,
  Cpu,
  CreditCard,
  FolderOpen,
  House,
  Inbox,
  Keyboard,
  LifeBuoy,
  MessageSquare,
  NotebookPen,
  Plug,
  Search,
  Settings,
  SquarePen,
  X,
} from "lucide-react";
import { api, IS_WEB, type ApiChatSummary } from "../lib/api";
import { cn } from "../lib/cn";
import { modShortcut } from "../lib/platform";
import { bucketFor, useApp } from "../lib/store";
import { RowIconButton, useModalFocus } from "./page/Page";
import { useFinanceShown } from "./Sidebar";

interface Place {
  id: string;
  label: string;
  /** Other words people type for it. */
  words: string;
  icon: ReactNode;
  shortcut?: string;
  go: () => void;
}

type Result = { id: string; section: "Chats" | "Go to"; place?: Place; chat?: ApiChatSummary; line?: string };

/** The places in the app, named as in the sidebar and in Settings. */
function usePlaces(): Place[] {
  const { openLanding, setView, openSettings } = useApp.getState();
  const finance = useFinanceShown();
  return useMemo(() => {
    const newChat: Place = { id: "new", label: "New chat", words: "start fresh", icon: <SquarePen />, shortcut: modShortcut("N"), go: () => openLanding() };
    const settings: Place = { id: "settings", label: "Settings", words: "preferences options", icon: <Settings />, shortcut: modShortcut(","), go: () => openSettings("general") };
    if (IS_WEB) return [newChat, settings];
    return [
      newChat,
      { id: "home", label: "Home", words: "today calendar week", icon: <House />, go: () => setView("today") },
      { id: "inbox", label: "Inbox", words: "results approve", icon: <Inbox />, go: () => setView("inbox") },
      { id: "notes", label: "Notes", words: "write", icon: <NotebookPen />, go: () => setView("notes") },
      { id: "meetings", label: "Meetings", words: "record transcript call", icon: <AudioLines />, go: () => setView("meetings") },
      { id: "scheduled", label: "Scheduled", words: "tasks jobs automation repeat", icon: <Clock />, go: () => setView("scheduled") },
      { id: "crew", label: "Crew", words: "members helpers group", icon: <Bot />, go: () => setView("crew") },
      ...(finance ? [{ id: "finance", label: "Finance", words: "money stocks portfolio", icon: <ChartLine />, go: () => setView("finance") }] : []),
      { id: "projects", label: "Projects", words: "folders files", icon: <FolderOpen />, go: () => setView("projects") },
      settings,
      { id: "models", label: "Models", words: "ai provider api keys", icon: <Cpu />, go: () => openSettings("models") },
      { id: "memory", label: "Memory", words: "remember forget memories", icon: <Brain />, go: () => openSettings("memory") },
      { id: "apps", label: "Connected apps", words: "connectors integrations gmail calendar slack", icon: <Plug />, go: () => openSettings("connectors") },
      { id: "skills", label: "Skills", words: "teach store", icon: <BookOpen />, go: () => openSettings("skills") },
      { id: "usage", label: "Usage & plan", words: "limit cost spending", icon: <BarChart3 />, go: () => openSettings("usage") },
      { id: "plan", label: "Upgrade plan", words: "pro max pay billing price", icon: <CreditCard />, go: () => setView("plan") },
      { id: "shortcuts", label: "Keyboard shortcuts", words: "keys", icon: <Keyboard />, go: () => openSettings("shortcuts") },
      { id: "help", label: "Help & about", words: "report problem guides version update support", icon: <LifeBuoy />, go: () => openSettings("help") },
    ];
  }, [openLanding, setView, openSettings, finance]);
}

const wordsOf = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean);

/** A piece of a message without its bold, code, table and heading marks. */
const plain = (text: string) => text.replace(/\*\*|`+|\||-{3,}|#+(?=\s)/g, " ").replace(/\s+/g, " ").trim();

/** `text` from just before the first match, so a match late in a message is in sight. */
function around(text: string, words: string[]) {
  const lower = text.toLowerCase();
  const at = Math.min(...words.map((w) => lower.indexOf(w)).filter((i) => i >= 0));
  if (!(at > 40 && at < Infinity)) return text;
  const from = text.indexOf(" ", at - 30);
  return `…${text.slice(from >= 0 && from < at ? from + 1 : at)}`;
}

function Marked({ text, words }: { text: string; words: string[] }) {
  if (words.length === 0) return <>{text}</>;
  const any = new RegExp(`(${words.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "gi");
  return <>{text.split(any).map((part, i) => (i % 2 ? <mark key={i} className="rounded-[2px] bg-accent/25 text-ink">{part}</mark> : part))}</>;
}

/** Quick search (Ctrl/Cmd+K): your chats by name or by what was said in them, and every place in the app. */
export function SearchModal() {
  const open = useApp((s) => s.searchOpen);
  return open ? <SearchWindow /> : null;
}

function SearchWindow() {
  const close = () => useApp.getState().setSearchOpen(false);
  const summaries = useApp((s) => s.chatSummaries);
  const current = useApp((s) => (s.view === "chat" ? s.activeChatId : null));
  const places = usePlaces();
  const focus = useModalFocus();
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [said, setSaid] = useState<{ q: string; hits: { id: string; excerpt: string }[] }>({ q: "", hits: [] });
  const q = query.trim();
  const words = useMemo(() => wordsOf(q), [q]);

  // Names and last messages are matched at once; what was said earlier comes from the files.
  useEffect(() => {
    if (IS_WEB || q.length < 2) return;
    let stale = false;
    const t = setTimeout(() => {
      api.searchChats(q).then((hits) => !stale && setSaid({ q, hits }), () => {});
    }, 150);
    return () => {
      stale = true;
      clearTimeout(t);
    };
  }, [q]);

  const results = useMemo(() => {
    const has = (text: string) => words.every((w) => text.toLowerCase().includes(w));
    const chat = (c: ApiChatSummary, line = c.last_preview || c.preview || ""): Result => ({ id: `chat-${c.id}`, section: "Chats", chat: c, line });
    const go = (p: Place): Result => ({ id: `go-${p.id}`, section: "Go to", place: p });
    if (words.length === 0) return [...summaries.filter((c) => c.id !== current).slice(0, 6).map((c) => chat(c)), ...places.map(go)];

    const byName = summaries.filter((c) => has(c.title));
    const byLast = summaries.filter((c) => !byName.includes(c) && has(`${c.title} ${c.last_preview ?? ""} ${c.preview ?? ""}`));
    const listed = new Set([...byName, ...byLast].map((c) => c.id));
    const byId = new Map(summaries.map((c) => [c.id, c]));
    const bySaid = (said.q === q ? said.hits : []).flatMap((h) => {
      const c = byId.get(h.id);
      return c && !listed.has(h.id) ? [chat(c, h.excerpt)] : [];
    });
    const chats = [...[...byName, ...byLast].map((c) => chat(c)), ...bySaid].slice(0, 40);
    const there = places.filter((p) => has(`${p.label} ${p.words}`)).map(go);
    // "not" means Notes before a chat about notaries; other words are looked up in chats first.
    const named = there.some((r) => r.place!.label.toLowerCase().startsWith(words[0]));
    return named ? [...there, ...chats] : [...chats, ...there];
  }, [words, q, summaries, current, places, said]);

  const active = Math.min(at, results.length - 1);
  useEffect(() => {
    document.getElementById(`search-${results[active]?.id}`)?.scrollIntoView({ block: "nearest" });
  }, [active, results]);

  const pick = (r: Result | undefined) => {
    if (!r) return;
    close();
    if (r.place) r.place.go();
    else void useApp.getState().openChat(r.chat!.id);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") close();
    else if (e.key === "ArrowDown") setAt(Math.min(active + 1, results.length - 1));
    else if (e.key === "ArrowUp") setAt(Math.max(active - 1, 0));
    // Enter that ends a word being composed (Japanese, Chinese) isn't a choice.
    else if (e.key === "Enter" && !e.nativeEvent.isComposing) pick(results[active]);
    else return;
    e.preventDefault();
  };

  const sections = [...new Set(results.map((r) => r.section))];
  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/40 backdrop-blur-sm px-4 pt-[8vh] animate-fade-in"
      onMouseDown={(e) => e.target === e.currentTarget && close()}
    >
      <div
        {...focus}
        role="dialog"
        aria-modal="true"
        aria-label="Search"
        className="flex max-h-[76vh] w-full max-w-[640px] flex-col overflow-hidden rounded-2xl border border-line bg-paper-raised shadow-pop outline-none"
      >
        <div className="flex items-center gap-3 border-b border-line px-4 py-3">
          <Search aria-hidden className="h-4 w-4 shrink-0 text-ink-muted" />
          <input
            autoFocus
            role="combobox"
            aria-label="Search"
            aria-expanded
            aria-controls="search-results"
            aria-activedescendant={results[active] ? `search-${results[active].id}` : undefined}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setAt(0);
            }}
            onKeyDown={onKeyDown}
            placeholder={IS_WEB ? "Search your chats" : "Search your chats, or go to a page"}
            className="h-7 min-w-0 flex-1 bg-transparent text-[15px] text-ink placeholder:text-ink-muted focus:outline-none"
          />
          <RowIconButton label="Close" onClick={close} className="-mr-1.5 shrink-0">
            <X />
          </RowIconButton>
        </div>

        <div id="search-results" role="listbox" aria-label="Results" className="min-h-0 flex-1 overflow-y-auto p-1.5">
          {results.length === 0 && (
            <p className="px-4 py-10 text-center text-[13px] text-ink-muted">
              Nothing found for <span className="break-words text-ink">{q}</span>
            </p>
          )}
          {sections.map((section) => (
            <div key={section} role="group" aria-label={section}>
              <p aria-hidden className="px-2.5 pb-1 pt-2.5 text-[11.5px] font-medium text-ink-muted">
                {section === "Chats" && words.length === 0 ? "Recent chats" : section}
              </p>
              {results.map((r, i) => {
                if (r.section !== section) return null;
                // Muted text is too pale on the highlight.
                const quiet = i === active ? "text-ink" : "text-ink-muted";
                return (
                  <div
                    key={r.id}
                    id={`search-${r.id}`}
                    role="option"
                    aria-selected={i === active}
                    // Move, not enter: the list scrolling under a still pointer isn't a choice.
                    onMouseMove={() => i !== active && setAt(i)}
                    onClick={() => pick(r)}
                    className={cn(
                      "flex min-h-9 cursor-pointer items-center gap-3 rounded-[10px] px-2.5 py-1.5 text-[13.5px] text-ink [&>svg]:h-4 [&>svg]:w-4 [&>svg]:shrink-0 [&>svg]:text-ink-muted",
                      i === active && "bg-state-hover",
                    )}
                  >
                    {r.place ? r.place.icon : <MessageSquare />}
                    <span className="min-w-0 flex-1">
                      <span className="block truncate">
                        <Marked text={r.place ? r.place.label : r.chat!.title || "Untitled chat"} words={words} />
                      </span>
                      {r.line && (
                        <span className={cn("block truncate text-[11.5px]", quiet)}>
                          <Marked text={around(plain(r.line), words)} words={words} />
                        </span>
                      )}
                    </span>
                    {r.place?.shortcut && <span className={cn("shrink-0 font-mono text-[11px]", quiet)}>{r.place.shortcut}</span>}
                    {r.chat && <span className={cn("shrink-0 text-[11.5px]", quiet)}>{bucketFor(r.chat.updated_at)}</span>}
                    {i === active && <CornerDownLeft aria-hidden />}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
