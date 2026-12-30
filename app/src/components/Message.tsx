/* Hallmark · genre: modern-minimal · macrostructure: Workbench · design-system: design.md · designed-as-app */

import { memo, useState, useCallback, useEffect, useMemo, useRef, lazy, Suspense } from "react";
import { Visual, isVisualLang, splitVisuals } from "./Visuals";
import { writtenOut } from "./UiBlock";
import { THINKING_WORDS, shuffled } from "../lib/thinkingWords";
import ReactMarkdown, { defaultUrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import { Prism as SyntaxHighlighter } from "react-syntax-highlighter";
import { oneLight } from "react-syntax-highlighter/dist/esm/styles/prism";
import { oneDark } from "react-syntax-highlighter/dist/esm/styles/prism";
import { useResolvedTheme } from "../lib/theme";
import {
  Copy,
  Check as CheckIcon,
  RefreshCcw,
  ThumbsDown,
  ChevronDown,
  Edit2,
  CheckCircle2,
  XCircle,
  Loader2,
  ShieldAlert,
  GitFork,
  BookmarkPlus,
  LayoutDashboard,
  ArrowRightLeft,
  Gauge,
} from "lucide-react";
import { cn } from "../lib/cn";
import { protectCurrency } from "../lib/markdown";
import { ThinkingOrb, type OrbState } from "thinking-orbs";
import { getIcon } from "./ActivityBlocks";
import type { Activity, MessagePart, MessageUsage } from "../lib/store";
import { useApp } from "../lib/store";
import { Logo } from "./Logo";
import { IconButton } from "./IconButton";
import type { Message as Msg } from "../lib/store";
import { api } from "../lib/api";
import { FileChip, LocalFileLink, looksLikeFile, useFileCheck } from "./FileChip";
import { ImageCard } from "./ImageCard";
import { ActionCard } from "./ActionCard";
import { cardsIn, isCardPart } from "../lib/cards";
import { CrewAvatar } from "./crew/CrewAvatar";
import { AttachmentChip } from "./AttachmentChip";
import { Lightbox } from "./Lightbox";
import { memberInk, parseMentions, ROOM_PREFIX, splitBubbles, type GroupSlot } from "./crew/groupChat";

const safeDecode = (s: string) => { try { return decodeURIComponent(s); } catch { return s; } };
// A Windows drive path as markdown hands it over: C:/… or C:\… (the backslash arrives as %5C).
const DRIVE_PATH = /^[A-Za-z]:(?:[\\/]|%5C)/i;
// A reply's link to a file on this computer, as a path (file:// and %-escapes removed, file:///C:/… made C:/…), or null for web links.
function localPath(href: string): string | null {
  if (/^(https?|mailto|tel|ircs?|xmpp):/i.test(href) || href.startsWith("#")) return null;
  return safeDecode(href.replace(/^file:(\/\/(localhost)?)?/i, "")).replace(/^\/([A-Za-z]:[\\/])/, "$1");
}

// recharts is heavy; load it only when a reply actually contains a chart.
const FinanceShow = lazy(() => import("./finance/FinanceShow").then((m) => ({ default: m.FinanceShow })));

function formatTime(ts: number): string {
  if (!ts) return "";
  return new Date(ts).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function formatTokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
}

function UsageCaption({ usage }: { usage: MessageUsage }) {
  const cost = usage.costUsd != null ? ` · $${usage.costUsd.toFixed(4)}` : "";
  return (
    <span className="whitespace-nowrap font-mono" title={`${usage.input.toLocaleString()} in / ${usage.output.toLocaleString()} out${cost}`}>
      ↑{formatTokens(usage.input)} ↓{formatTokens(usage.output)}{cost}
    </span>
  );
}

// ---- Code block with copy, preview tabs, and running capabilities ----
function CodeBlock({
  language,
  code,
}: {
  language: string;
  code: string;
}) {
  const [copied, setCopied] = useState(false);
  // Pages open on their rendered view; people read the result, not the source.
  const [activeTab, setActiveTab] = useState<"code" | "preview">(() =>
    ["html", "svg"].includes((language || "").toLowerCase()) ? "preview" : "code",
  );
  const [runOutput, setRunOutput] = useState<{ stdout: string; stderr: string } | null>(null);
  const [running, setRunning] = useState(false);
  // Pick the syntax theme for the live (resolved) color scheme so code blocks
  // flip with dark mode instead of staying pinned to oneLight.
  const resolvedTheme = useResolvedTheme();
  const syntaxStyle = resolvedTheme === "dark" ? oneDark : oneLight;

  const copy = useCallback(() => {
    navigator.clipboard.writeText(code).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1800);
  }, [code]);

  const langLower = (language || "").toLowerCase();
  const isPreviewable = ["html", "svg"].includes(langLower);
  const isExecutable = ["javascript", "js", "python", "py"].includes(langLower);
  const hasPreviewTab = isPreviewable || isExecutable;

  const runCode = async () => {
    setRunning(true);
    setRunOutput(null);
    if (langLower === "python" || langLower === "py") {
      try {
        const res = await api.runPythonCode(code);
        // The engine reports a missing Python as plain stderr; say where to fix it.
        const noPython = !res.stdout && /os error 2|program not found|cannot find the (file|path)/i.test(res.stderr);
        setRunOutput(noPython ? { stdout: "", stderr: "Python isn't set up yet. Open Settings, Help & about, Office file support to set it up." } : res);
      } catch (e: any) {
        const missing = /python|runtime|not (installed|set up)|no such file/i.test(String(e?.message));
        setRunOutput({
          stdout: "",
          stderr: missing
            ? "Python isn't set up yet. Open Settings, Help & about, Office file support to set it up."
            : "zWork couldn't run this code. Try again in a moment.",
        });
      }
    } else if (langLower === "javascript" || langLower === "js") {
      const logs: string[] = [];
      const originalLog = console.log;
      console.log = (...args) => {
        logs.push(args.map(x => typeof x === "object" ? JSON.stringify(x) : String(x)).join(" "));
      };
      try {
        const result = new Function(code)();
        if (result !== undefined) {
          logs.push(`Returned: ${typeof result === "object" ? JSON.stringify(result) : String(result)}`);
        }
        setRunOutput({ stdout: logs.join("\n"), stderr: "" });
      } catch (e: any) {
        setRunOutput({ stdout: logs.join("\n"), stderr: e.message || "This code stopped with an error." });
      } finally {
        console.log = originalLog;
      }
    }
    setRunning(false);
  };

  return (
    <div className="group/code relative my-2 rounded-xl border border-line overflow-hidden">
      <div className="flex items-center justify-between bg-paper-sunken px-3 py-1 border-b border-line">
        <div className="flex items-center gap-2">
          <span className="text-[11px] font-mono text-ink-faint uppercase">{language || "code"}</span>
          {hasPreviewTab && (
            <div className="flex border-l border-line pl-2 gap-1">
              <button
                type="button"
                onClick={() => setActiveTab("code")}
                className={cn(
                  "px-2 py-0.5 rounded text-[10.5px] font-medium transition-colors cursor-pointer",
                  activeTab === "code"
                    ? "bg-ink/5 text-ink"
                    : "text-ink-muted hover:bg-paper hover:text-ink"
                )}
              >
                Code
              </button>
              <button
                type="button"
                onClick={() => {
                  setActiveTab("preview");
                  if (isExecutable && !runOutput) {
                    void runCode();
                  }
                }}
                className={cn(
                  "px-2 py-0.5 rounded text-[10.5px] font-medium transition-colors cursor-pointer",
                  activeTab === "preview"
                    ? "bg-ink/5 text-ink"
                    : "text-ink-muted hover:bg-paper hover:text-ink"
                )}
              >
                {isPreviewable ? "Preview" : "Run Output"}
              </button>
            </div>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={copy}
            aria-label="Copy code"
            className="press rounded p-1 text-ink-muted hover:bg-paper hover:text-ink cursor-pointer"
          >
            {copied ? <CheckIcon className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
          </button>
        </div>
      </div>

      {activeTab === "code" ? (
        <SyntaxHighlighter
          language={language || "text"}
          style={syntaxStyle as Record<string, React.CSSProperties>}
          customStyle={{
            margin: 0,
            borderRadius: 0,
            fontSize: "13px",
            background: "transparent",
            padding: "12px 16px",
          }}
          codeTagProps={{ style: { fontFamily: "var(--font-mono, monospace)" } }}
        >
          {code}
        </SyntaxHighlighter>
      ) : (
        <div className="bg-paper p-4 overflow-auto min-h-[150px] max-h-[400px]">
          {isPreviewable ? (
            <iframe
              srcDoc={
                langLower === "svg"
                  ? `<html><body style="margin:0;display:flex;align-items:center;justify-content:center;height:100vh;">${code}</body></html>`
                  : code
              }
              title="HTML Sandbox"
              sandbox="allow-scripts"
              className="w-full h-[250px] border-0 bg-paper rounded-lg"
            />
          ) : (
            <div className="font-mono text-[12px] whitespace-pre-wrap leading-relaxed">
              {running ? (
                <div className="flex items-center gap-2 text-ink-muted animate-pulse">
                  <span className="h-2 w-2 rounded-full bg-accent animate-ping" />
                  Running script...
                </div>
              ) : (
                <div className="space-y-2">
                  {isExecutable && (
                    <div className="flex justify-end">
                      <button
                        type="button"
                        onClick={runCode}
                        className="rounded bg-accent/10 hover:bg-accent/20 text-accent px-2 py-1 text-[11px] font-medium cursor-pointer"
                      >
                        Re-run
                      </button>
                    </div>
                  )}
                  {runOutput?.stdout && (
                    <div className="text-ink-muted">
                      <div className="text-[10px] text-ink-faint font-semibold uppercase tracking-wider mb-1">STDOUT</div>
                      <div className="bg-paper-sunken p-2.5 rounded border border-line font-mono">{runOutput.stdout}</div>
                    </div>
                  )}
                  {runOutput?.stderr && (
                    <div className="text-error">
                      <div className="text-[10px] text-error font-semibold uppercase tracking-wider mb-1">STDERR</div>
                      <div className="bg-error/5 p-2.5 rounded border border-error/20 font-mono">{runOutput.stderr}</div>
                    </div>
                  )}
                  {!runOutput?.stdout && !runOutput?.stderr && (
                    <div className="text-ink-faint italic">Execution finished with no output.</div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

// ---- Markdown renderer with KaTeX and code blocks ----
export function AssistantMarkdown({
  content,
  streaming,
}: {
  content: string;
  /** The reply is still arriving: a chart or diagram whose closing fence hasn't come yet shows a placeholder. */
  streaming?: boolean;
}) {
  const openFenceAt = useMemo(() => (streaming ? openFenceStart(content) : -1), [content, streaming]);
  // Inline `path/to/file.xlsx` spans that exist on disk render as file chips.
  const candidates = useMemo(
    () => Array.from(new Set(Array.from(content.matchAll(/`([^`\n]+)`/g), (m) => m[1].trim()).filter(looksLikeFile))),
    [content],
  );
  const isFile = useFileCheck(candidates);
  return (
    <div className="sel-hug">
    <ReactMarkdown
      // Links (not images) may point at a file on this computer; FileChip decides what a click does.
      urlTransform={(url, key) => ((key === "href" || key === "src") && (/^file:/i.test(url) || DRIVE_PATH.test(url)) ? url : defaultUrlTransform(url))}
      remarkPlugins={[remarkGfm, remarkMath]}
      rehypePlugins={[rehypeKatex]}
      components={{
        code({ className, children, node, ...props }) {
          const match = /language-([\w-]+)/.exec(className || "");
          const language = match ? match[1] : "";
          const codeStr = String(children).replace(/\n$/, "");
          // Detect block code (children will be multi-line or language is set)
          if (isVisualLang(language)) {
            const at = node?.position?.start.offset ?? -1;
            return <Visual lang={language} code={codeStr} open={openFenceAt >= 0 && at >= openFenceAt} />;
          }
          if (language === "finance-show") return <Suspense fallback={null}><FinanceShow code={codeStr} /></Suspense>;
          if (language || codeStr.includes("\n")) {
            return (
              <CodeBlock
                language={language}
                code={codeStr}
              />
            );
          }
          if (looksLikeFile(codeStr) && isFile(codeStr)) {
            return <FileChip path={codeStr} />;
          }
          // Inline code
          return (
            <code className="rounded bg-paper-sunken px-1.5 py-0.5 text-[0.8667em] font-mono text-ink" {...props}>
              {children}
            </code>
          );
        },
        pre({ children }) {
          return <>{children}</>;
        },
        p({ children }) {
          return <p className="mb-4 last:mb-0 leading-[1.7]"><span className="sel-text">{children}</span></p>;
        },
        h1({ children }) {
          return <h1 className="mb-2 mt-5 text-[1.2667em] font-bold text-ink"><span className="sel-text">{children}</span></h1>;
        },
        h2({ children }) {
          return <h2 className="mb-2 mt-6 text-[1.1333em] font-semibold text-ink first:mt-0"><span className="sel-text">{children}</span></h2>;
        },
        h3({ children }) {
          return <h3 className="mb-1.5 mt-5 text-[1em] font-semibold text-ink first:mt-0"><span className="sel-text">{children}</span></h3>;
        },
        ul({ children }) {
          return <ul className="mb-4 list-disc space-y-1.5 pl-5 marker:text-ink-faint">{children}</ul>;
        },
        ol({ children }) {
          return <ol className="mb-4 list-decimal space-y-1.5 pl-5 marker:text-ink-faint">{children}</ol>;
        },
        li({ children }) {
          return <li className="pl-0.5 leading-[1.7]"><span className="sel-text">{children}</span></li>;
        },
        blockquote({ children }) {
          return (
            <blockquote className="my-2 border-l-2 border-line-strong pl-3 text-ink-muted italic">
              {children}
            </blockquote>
          );
        },
        table({ children }) {
          return (
            <div className="my-2 overflow-x-auto">
              <table className="w-full border-collapse text-[0.8667em]">{children}</table>
            </div>
          );
        },
        th({ children }) {
          return (
            <th className="border border-line bg-ink/5 px-3 py-1.5 text-left font-semibold">
              <span className="sel-text">{children}</span>
            </th>
          );
        },
        td({ children }) {
          return <td className="border border-line px-3 py-1.5"><span className="sel-text">{children}</span></td>;
        },
        a({ href, children }) {
          // A link to a file on this computer ([Report.docx](/Users/…/Report.docx)): a new tab can't open it, the user's own app can.
          // It becomes a chip only once the backend confirms the file exists, like a path in backticks.
          const local = href ? localPath(href) : null;
          if (local && looksLikeFile(local)) return <LocalFileLink path={local}>{children}</LocalFileLink>;
          // Any other file link (a folder, a drive path) would only open a blank tab: keep its words.
          if (href && (/^file:/i.test(href) || DRIVE_PATH.test(href))) return <>{children}</>;
          return (
            <a
              href={href}
              target="_blank"
              rel="noreferrer"
              className="text-ink underline underline-offset-2 hover:opacity-70"
            >
              {children}
            </a>
          );
        },
        strong({ children }) {
          return <strong className="font-semibold text-ink">{children}</strong>;
        },
        hr() {
          return <hr className="my-4 border-line" />;
        },
        // GFM task-list boxes ("- [ ] ...") are read-only; name them so screen readers say what they mean.
        input({ type, checked }) {
          if (type !== "checkbox") return null;
          return <input type="checkbox" checked={!!checked} disabled readOnly aria-label={checked ? "Done" : "To do"} className="mr-1.5 align-[-0.125em] accent-accent" />;
        },
        img({ src, alt }) {
          return typeof src === "string" ? <MarkdownImage src={src} alt={alt ?? ""} /> : null;
        },
      }}
    >
      {protectCurrency(content)}
    </ReactMarkdown>
    </div>
  );
}

// ---- User message bubble ----
// Edit loads the message into the main composer (see ChatInput); the bubble
// only marks itself while it's being edited.
// A picture inside a reply: shown at reading width, opens full size on click.
// One the agent saved on this computer (a chart, a GIF in the outputs folder)
// is loaded through the backend, since the window can't read local paths.
function MarkdownImage({ src: raw, alt }: { src: string; alt: string }) {
  const [open, setOpen] = useState(false);
  const local = /^(data|blob):/i.test(raw) ? null : localPath(raw);
  const [loaded, setLoaded] = useState<string | null>(null);
  useEffect(() => {
    if (!local) return;
    let url: string | null = null;
    api.outputFile(local).then((b) => setLoaded((url = URL.createObjectURL(b))), () => setLoaded(null));
    return () => {
      if (url) URL.revokeObjectURL(url);
    };
  }, [local]);
  const src = local ? loaded : raw;
  if (!src) return alt ? <span className="text-ink-muted">{alt}</span> : null;
  return (
    <>
      <button
        type="button"
        aria-label={alt ? `View ${alt}` : "View image"}
        onClick={() => setOpen(true)}
        className="ring-focus my-2 block cursor-zoom-in overflow-hidden rounded-xl border border-line bg-paper-sunken"
      >
        <img src={src} alt={alt} loading="lazy" className="block max-h-[360px] max-w-full object-contain" />
      </button>
      {open && <Lightbox src={src} alt={alt || "Image"} caption={alt || undefined} onClose={() => setOpen(false)} />}
    </>
  );
}

function UserBubble({
  message,
  attachments,
  streaming,
}: {
  message: Msg;
  attachments: NonNullable<Msg["attachments"]>;
  streaming: boolean;
}) {
  const startEditMessage = useApp((s) => s.startEditMessage);
  const beingEdited = useApp((s) => s.editing?.messageId === message.id);

  return (
    <div className="sel-hug group flex w-full justify-end">
      <div className={cn("max-w-[75%] min-w-0 transition-opacity", beingEdited && "opacity-60")}>
        {attachments.length > 0 && (
          <div className="mb-1.5 flex flex-wrap justify-end gap-2">
            {attachments.map((a, i) => (
              <AttachmentChip
                key={`${message.id}-att-${i}`}
                name={a.name}
                kind={a.kind}
                size={a.size}
                src={a.previewUrl ?? a.dataUrl}
                large
              />
            ))}
          </div>
        )}

        <div className="relative">
          <div
            className={cn(
              "rounded-[20px] bg-state-selected px-4 py-2.5 text-[length:var(--message-size,15px)] leading-[1.6] text-ink break-words whitespace-pre-wrap",
              beingEdited && "outline-dashed outline-1 outline-line-strong",
            )}
          >
            <span className="sel-text">{message.content.trim()}</span>
          </div>
          {!streaming && !beingEdited && (
            <button
              type="button"
              onClick={() => startEditMessage(message.id)}
              title="Edit message"
              aria-label="Edit message"
              className="press absolute -left-8 top-1/2 -translate-y-1/2 rounded-lg p-1.5 text-ink-faint opacity-0 transition-opacity hover:bg-state-hover hover:text-ink focus-visible:opacity-100 group-hover:opacity-100"
            >
              <Edit2 className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        <p className="mt-1 text-right text-[11px] text-ink-faint">
          <span className="sel-text">{beingEdited ? "Editing below" : formatTime(message.createdAt)}</span>
        </p>
      </div>
    </div>
  );
}

type ProcessEntry =
  | { kind: "thinking"; part: Extract<MessagePart, { kind: "thinking" }>; i: number }
  | { kind: "narration"; part: Extract<MessagePart, { kind: "narration" }>; i: number }
  | { kind: "tool"; part: Extract<MessagePart, { kind: "tool" }>; i: number };

/**
 * A compact, expandable panel that groups the model's internal process
 * (thinking blocks, mid-run narration, and tool calls) and sits above the
 * actual assistant message. This separates "what the model did" from "the
 * message for the user" instead of interleaving them inline. Text the model
 * streams between tool calls is narration — it lives here, not in the answer.
 */
function ProcessPanel({
  parts,
  streaming,
  lastPartIdx,
  chatId,
  messageId,
  compact,
}: {
  parts: MessagePart[];
  streaming?: boolean;
  lastPartIdx: number;
  chatId?: string;
  messageId: string;
  /** Stay folded while live (group chats): the one-line shimmering status is the whole show. */
  compact?: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  // Auto-open tracking: the panel opens itself while the model is visibly
  // working, and folds back down when the run finishes so the final answer
  // stands alone. Once the user clicks the toggle, auto behavior stops —
  // their choice wins for the rest of the stream.
  const [autoExpanded, setAutoExpanded] = useState(false);
  const [manual, setManual] = useState(false);
  const processEntries = useMemo<ProcessEntry[]>(() => {
    const entries: ProcessEntry[] = [];
    parts.forEach((part, i) => {
      if (part.kind === "thinking") entries.push({ kind: "thinking", part, i });
      else if (part.kind === "narration") entries.push({ kind: "narration", part, i });
      else if (part.kind === "tool" && !isCardPart(part)) entries.push({ kind: "tool", part, i });
    });
    return entries;
  }, [parts]);

  useEffect(() => {
    if (compact || !streaming || manual || processEntries.length === 0) return;
    const latest = parts[lastPartIdx];
    if (latest && (latest.kind === "thinking" || latest.kind === "narration" || (latest.kind === "tool" && !latest.done))) {
      setExpanded(true);
      setAutoExpanded(true);
    }
  }, [compact, streaming, manual, processEntries.length, lastPartIdx, parts]);

  // When the stream ends, fold an auto-opened panel back down so the final
  // answer stands alone. A panel the user opened themselves stays open.
  useEffect(() => {
    if (!streaming && autoExpanded) {
      setExpanded(false);
      setAutoExpanded(false);
    }
  }, [streaming, autoExpanded]);

  if (processEntries.length === 0) return null;

  const latest = processEntries[processEntries.length - 1];
  // The process is "live" until answer text follows it or the stream ends. A
  // finished step counts too: the model is reading its result, and a quiet
  // panel there looks like zWork stopped.
  const trailingIsAnswer = parts[lastPartIdx]?.kind === "text";
  const isActive = streaming && !trailingIsAnswer;

  const thoughtCount = processEntries.filter((e) => e.kind === "thinking").length;
  const narrationCount = processEntries.filter((e) => e.kind === "narration").length;
  const toolCount = processEntries.filter((e) => e.kind === "tool").length;

  let summary: string;
  if (isActive && (latest.kind === "thinking" || (latest.kind === "tool" && latest.part.done))) {
    summary = "Thinking…";
  } else if (isActive && latest.kind === "narration") {
    const words = latest.part.text.trim().split(/\s+/).slice(0, 8).join(" ");
    summary = words || "Working…";
  } else if (isActive && latest.kind === "tool") {
    summary = `${latest.part.label}…`;
  } else {
    const bits: string[] = [];
    if (thoughtCount + narrationCount > 0) bits.push("Thought");
    if (toolCount > 0) bits.push(`${toolCount} step${toolCount === 1 ? "" : "s"}`);
    summary = bits.join(" · ") || "Process";
  }

  return (
    <div className="mb-2.5">
      <button
        type="button"
        onClick={() => {
          setManual(true);
          setAutoExpanded(false);
          setExpanded((v) => !v);
        }}
        className="press flex max-w-full items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[12px] font-medium text-ink-faint hover:text-ink-muted hover:bg-state-hover"
      >
        <ChevronDown
          className={cn(
            "h-3 w-3 shrink-0 transition-transform duration-200",
            expanded && "rotate-180",
          )}
        />
        <span className={cn("truncate", isActive && "shimmer-text")}>{summary}</span>
      </button>
      {expanded && (
        <div className="mt-1.5 space-y-1.5">
          {processEntries.map((entry) => {
            if (entry.kind === "thinking") {
              return (
                <ThinkingBlock
                  key={`thinking-${entry.i}`}
                  text={entry.part.text}
                  active={streaming && entry.i === lastPartIdx}
                />
              );
            }
            if (entry.kind === "narration") {
              return (
                <NarrationBlock
                  key={`narration-${entry.i}`}
                  text={entry.part.text}
                  active={streaming && entry.i === lastPartIdx}
                />
              );
            }
            return (
              <ToolCallAccordion
                key={`tool-${entry.part.id || entry.i}`}
                part={entry.part}
                chatId={chatId}
                messageId={messageId}
              />
            );
          })}
        </div>
      )}
    </div>
  );
}

function ThinkingBlock({ text, active }: { text: string; active?: boolean }) {
  const trimmed = text.trim();
  if (!trimmed) return null;
  return (
    <div className="border-l-2 border-line pl-3 text-[13px] italic leading-[1.6] text-ink-faint">
      <TypewriterText text={trimmed} active={!!active} />
    </div>
  );
}

/** Mid-run spoken text ("Let me check that…") — readable process commentary,
 *  visually distinct from both private reasoning and the final answer. */
function NarrationBlock({ text, active }: { text: string; active?: boolean }) {
  const trimmed = text.trim();
  if (!trimmed) return null;
  return (
    <div className="border-l-2 border-line pl-3 text-[13.5px] leading-[1.6] text-ink-muted">
      <TypewriterText text={trimmed} active={!!active} />
    </div>
  );
}

/**
 * Plain-text renderer with a smoothed reveal, used while a text/thinking/
 * narration segment is still growing. Two jobs:
 *
 * 1. ReactMarkdown + KaTeX re-parse the whole block on every token, which
 *    makes fast streams feel chunky — active segments render as plain text
 *    and flip to markdown once the stream ends.
 * 2. SSE deltas arrive in bursts (several frames coalesce into one network
 *    read and one batched React render), so raw appends make text jump
 *    whole sentences at a time. This component buffers arrivals and reveals
 *    characters at a steady pace, accelerating with the backlog so it never
 *    lags far behind the stream, and snapping to the full text once idle.
 */
function TypewriterText({ text, active, visuals }: { text: string; active: boolean; visuals?: boolean }) {
  const [shown, setShown] = useState(active ? 0 : text.length);
  const textRef = useRef(text);
  const shownRef = useRef(shown);
  const carryRef = useRef(0);
  textRef.current = text;

  useEffect(() => {
    if (!active) {
      shownRef.current = textRef.current.length;
      setShown(textRef.current.length);
      return;
    }
    let raf = 0;
    let rafAliveAt = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const elapsed = Math.max(now - last, 0);
      last = now;
      const len = textRef.current.length;
      const backlog = len - shownRef.current;
      if (backlog > 0) {
        // ~60 chars/s at small backlogs, accelerating linearly with the
        // backlog (capped at 1200 c/s) so a burst clears in well under a
        // second instead of trailing the stream.
        const rate = Math.min(60 + backlog, 1200); // chars per second
        carryRef.current += (rate * elapsed) / 1000;
        const add = Math.floor(carryRef.current);
        if (add > 0) {
          carryRef.current -= add;
          let next = Math.min(len, shownRef.current + add);
          // Never split a UTF-16 surrogate pair at the reveal boundary.
          if (next < len && (text.charCodeAt(next) & 0xfc00) === 0xdc00) next += 1;
          shownRef.current = next;
          setShown(next);
        }
      }
    };
    const rafTick = (now: number) => {
      rafAliveAt = now;
      tick(now);
      raf = requestAnimationFrame(rafTick);
    };
    raf = requestAnimationFrame(rafTick);
    // rAF is frozen to zero in throttled/occluded webviews (an unfocused
    // overlay window, suspended in-app browsers) — timers still fire there.
    // Drive the reveal from an interval whenever frames stop coming so text
    // never freezes mid-stream.
    const interval = setInterval(() => {
      if (performance.now() - rafAliveAt < 200) return; // rAF is healthy
      tick(performance.now());
    }, 30);
    return () => {
      cancelAnimationFrame(raf);
      clearInterval(interval);
    };
  }, [active]);

  if (!visuals) return <span className="whitespace-pre-wrap">{text.slice(0, shown)}</span>;
  // A reply's charts and diagrams never show as raw JSON or mermaid source while it streams.
  return (
    <>
      {splitVisuals(text.slice(0, shown)).map((seg, i) =>
        seg.kind === "text" ? (
          <span key={i} className="whitespace-pre-wrap">{seg.text}</span>
        ) : (
          <Visual key={i} lang={seg.lang} code={seg.code} open={seg.open} />
        ),
      )}
    </>
  );
}

/** Where a still-open ``` fence starts in streamed markdown, or -1 when every fence is closed. */
function openFenceStart(md: string): number {
  let open = -1;
  let at = 0;
  for (const line of md.split("\n")) {
    if (/^ {0,3}```/.test(line)) open = open < 0 ? at : -1;
    at += line.length + 1;
  }
  return open;
}

// ---- Main Message component ----
// Memoised: every streamed event re-renders the chat, and without this each
// earlier reply re-parsed its markdown (and maths) on every event, which made
// long chats freeze the window. Earlier replies keep the same props.
export const Message = memo(MessageView);

function MessageView({
  message,
  onRetry,
  onBadResponse,
  onFork,
  onSaveSkill,
  onAddToHome,
  streaming,
  activities,
  status,
  group,
}: {
  message: Msg;
  onRetry?: (messageId: string) => void;
  onBadResponse?: (messageId: string) => void;
  /** Fork the chat with this message as the branch point. */
  onFork?: (messageId: string) => void;
  /** Only passed for a finished task's reply: asks zWork to save the steps as a skill. */
  onSaveSkill?: () => void;
  /** Only on the last finished reply: asks zWork to turn it into a Home widget. */
  onAddToHome?: () => void;
  streaming?: boolean;
  activities?: Activity[];
  status?: string;
  /** Set only in a crew group chat: this message is drawn as chat bubbles instead. */
  group?: GroupSlot;
}) {
  const isUser = message.role === "user";
  const [copied, setCopied] = useState(false);
  // Active chat id is needed so destructive-tool permission gates can resolve
  // against the right chat's gate endpoint.
  const chatId = useApp((s) => s.activeChatId) ?? undefined;
  const showWorkingPlaceholder = !isUser && !!streaming && message.parts.length === 0;

  // All hooks must run before any early return, or React throws error #300
  // ("Rendered fewer hooks than expected"). The textEntries useMemo below is
  // the one that used to sit after the isUser early return — moved up here.
  const parts = message.parts;
  const textEntries = useMemo(() => {
    const entries: { part: Extract<MessagePart, { kind: "text" }>; i: number }[] = [];
    parts.forEach((part, i) => {
      if (part.kind === "text") entries.push({ part, i });
    });
    return entries;
  }, [parts]);
  // Permission-recovery cards live on the same parts list as text/tool parts.
  // Rendered inline after the text body so the user sees the action hint in
  // the flow of the conversation, right where the failure happened.
  const recoveryEntries = useMemo(
    () => parts.filter((p): p is Extract<MessagePart, { kind: "permission_recovery" }> => p.kind === "permission_recovery"),
    [parts],
  );

  if (!isUser && !showWorkingPlaceholder && message.parts.length === 0 && (!activities || activities.length === 0)) {
    return null;
  }

  if (group) {
    return (
      <GroupMessage
        message={message}
        slot={group}
        streaming={!!streaming}
        chatId={chatId}
        onRetry={onRetry}
        onBadResponse={onBadResponse}
        onFork={onFork}
        onSaveSkill={onSaveSkill}
        onAddToHome={onAddToHome}
        copied={copied}
        onCopied={() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1800);
        }}
      />
    );
  }

  if (isUser) {
    const attachments = message.attachments ?? [];
    return <UserBubble message={message} attachments={attachments} streaming={!!streaming} />;
  }

  // While the agent works (no parts yet), the orb stands in for the logo
  // avatar and the row carries only the shimmering working label.
  if (showWorkingPlaceholder) {
    return <WorkingLabel status={status} />;
  }

  // Assistant message: separate the model's internal process (thinking,
  // mid-run narration, tool calls) from the response text shown to the user.
  // The process panel renders above the message body; the body contains only
  // text parts — the final answer.
  const lastPartIdx = parts.length - 1;
  const trailingIsText = parts.length > 0 && parts[lastPartIdx].kind === "text";
  const hasProcess = parts.some((p) => p.kind === "thinking" || p.kind === "narration" || (p.kind === "tool" && !isCardPart(p)));

  return (
    <div className="group flex w-full gap-3 justify-start">
      <AssistantMark orbState={streaming ? orbStateForParts(parts) : null} />
      <div className="min-w-0 flex-1 max-w-[min(92%,660px)]">
        {message.backupNote && (
          <p className="mb-1.5 flex items-start gap-1.5 text-[12px] leading-5 text-ink-muted">
            <ArrowRightLeft className="mt-[3px] h-3.5 w-3.5 shrink-0" aria-hidden />
            <span className="min-w-0">{message.backupNote}</span>
          </p>
        )}
        {message.spendNote && (
          <p className="mb-1.5 flex items-start gap-1.5 text-[12px] leading-5 text-ink-muted">
            <Gauge className="mt-[3px] h-3.5 w-3.5 shrink-0" aria-hidden />
            <span className="min-w-0">{message.spendNote}</span>
          </p>
        )}
        <div className="font-[family-name:var(--message-font)] text-[length:var(--message-size,15px)] leading-[1.7333] text-ink">
          {hasProcess && (
            <ProcessPanel
              parts={parts}
              streaming={streaming}
              lastPartIdx={lastPartIdx}
              chatId={chatId}
              messageId={message.id}
            />
          )}
          {textEntries.map(({ part, i }, idx) => {
            const isStreamingPart = streaming && i === lastPartIdx;
            const trimmed = part.text.trim();
            if (!trimmed) return null;
            if (isStreamingPart && textEntries.length === 1) {
              return (
                <div key={`text-${i}`} className={cn(idx > 0 && "mt-2")}>
                  <TypewriterText text={trimmed} active visuals />
                </div>
              );
            }
            return (
              <div key={`text-${i}`} className={cn(idx > 0 && "mt-2")}>
                <AssistantMarkdown content={trimmed} streaming={isStreamingPart} />
              </div>
            );
          })}
          {streaming && trailingIsText && (
            <span className="inline-block h-[1em] w-[2px] align-middle bg-ink animate-typing-cursor ml-0.5" />
          )}
          {/* Pictures land under the reply that talks about them. */}
          {parts.map((p) =>
            p.kind === "tool" && p.tool === "generate_image" ? <ImageCard key={`img-${p.id}`} part={p} /> : null,
          )}
          {/* Buttons the agent offers for a step only the person can take. */}
          {chatId &&
            cardsIn(parts).map((p) => (
              <ActionCard key={`card-${p.card.id}`} card={p.card} chatId={chatId} />
            ))}
          {recoveryEntries.map((r) => (
            <PermissionRecoveryCard key={r.id} message={r.message} />
          ))}
        </div>

        {/* Only under a finished reply: while it's being written they read as "done". */}
        {!streaming && <div className={cn(
          "mt-1 flex items-center gap-0.5 transition-opacity",
          message.resolvedModel ? "opacity-100" : "opacity-0 group-hover:opacity-100",
        )}>
          <IconButton
            icon={copied ? <CheckIcon className="h-3.5 w-3.5 text-success" /> : <Copy />}
            label={copied ? "Copied" : "Copy"}
            size="sm"
            onClick={() => {
              navigator.clipboard.writeText(writtenOut(message.content)).catch(() => {});
              setCopied(true);
              setTimeout(() => setCopied(false), 1800);
            }}
          />
          {onRetry && <IconButton icon={<RefreshCcw />} label="Regenerate" size="sm" onClick={() => onRetry(message.id)} />}
          <IconButton
            icon={<GitFork className="h-3.5 w-3.5" />}
            label="Fork from here"
            size="sm"
            onClick={() => onFork?.(message.id)}
          />
          {onSaveSkill && (
            <IconButton
              icon={<BookmarkPlus className="h-3.5 w-3.5" />}
              label="Save as a skill"
              size="sm"
              onClick={onSaveSkill}
            />
          )}
          {onAddToHome && <IconButton icon={<LayoutDashboard className="h-3.5 w-3.5" />} label="Add to Home" size="sm" onClick={onAddToHome} />}
          <IconButton
            icon={<ThumbsDown className={cn(message.feedback === "bad" && "text-error fill-error/20")} />}
            label={message.feedback === "bad" ? "Feedback logged" : "Bad response"}
            size="sm"
            active={message.feedback === "bad"}
            onClick={() => onBadResponse?.(message.id)}
          />
          <span className="ml-auto shrink-0 whitespace-nowrap text-[11px] text-ink-faint">{formatTime(message.createdAt)}</span>
          {message.usage && (
            <span className="min-w-0 truncate text-[11px] text-ink-faint">
              <UsageCaption usage={message.usage} />
            </span>
          )}
        </div>}
      </div>
    </div>
  );
}

/**
 * Inline tool-call segment — the model's request and its execution result,
 * shown as a small accordion in the process panel. Collapsed: label + status
 * (running shimmer / ok check / error x). Expanded: input + output.
 */
function ToolCallAccordion({
  part,
  chatId,
  // messageId was used by the old inline gate handler (handleResolve), which
  // moved to the composer's permission card. Kept in the prop interface for
  // API stability; prefixed to silence the unused warning.
  messageId: _messageId,
}: {
  part: Extract<MessagePart, { kind: "tool" }>;
  chatId?: string;
  messageId: string;
}) {
  const [expanded, setExpanded] = useState(false);
  const Icon = getIcon(part.tool || part.label);
  const running = !part.done;
  const errored = part.done && part.ok === false;
  const hasGate = !!part.pendingGate && !!chatId;

  let inputPreview: string | null = null;
  if (part.input && typeof part.input === "object") {
    try {
      inputPreview = JSON.stringify(part.input, null, 2);
    } catch {
      inputPreview = String(part.input);
    }
  }

  const canExpand = part.done && (part.result || inputPreview);

  return (
    <div className="my-1">
      <button
        type="button"
        disabled={!canExpand && !hasGate}
        onClick={() => {
          if (hasGate) {
            setExpanded((v) => !v);
          } else if (canExpand) {
            setExpanded((v) => !v);
          }
        }}
        className={cn(
          "press flex w-full items-center gap-2 rounded-lg border px-2.5 py-1.5 text-left text-[13px] transition-colors",
          hasGate
            ? "border-warning/20 bg-warning/5 text-warning hover:bg-warning/10"
            : errored
              ? "border-error/20 bg-error/5 text-error hover:bg-error/10"
              : "border-line bg-paper-sunken text-ink-muted hover:bg-paper hover:text-ink",
        )}
      >
        <Icon className="h-3.5 w-3.5 shrink-0" />
        <span className="flex-1 truncate">
          {running ? `${part.label}…` : part.label}
        </span>
        {running && <Loader2 className="h-3 w-3 shrink-0 animate-spin" />}
        {part.done && part.ok !== false && (
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-success" />
        )}
        {errored && <XCircle className="h-3.5 w-3.5 shrink-0 text-error" />}
        {(canExpand || hasGate) && (
          <ChevronDown
            className={cn(
              "h-3 w-3 shrink-0 transition-transform duration-200",
              expanded && "rotate-180",
            )}
          />
        )}
      </button>

      <div
        className={cn(
          "overflow-hidden transition-[max-height,opacity] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)]",
          expanded ? "max-h-[800px] opacity-100" : "max-h-0 opacity-0",
        )}
      >
        <div className="mt-1 flex flex-col gap-2">
          {hasGate && (
            <div className="rounded-lg border border-warning/20 bg-warning/5 px-3 py-2">
              <p className="text-[11.5px] leading-relaxed text-ink-muted">
                Permission required — respond in the card below to continue.
              </p>
            </div>
          )}

          {inputPreview && (
            <div>
              <div className="mb-0.5 text-[11px] font-medium uppercase tracking-wide text-ink-faint">Input</div>
              <pre className="overflow-x-auto rounded-md border border-line bg-paper-sunken px-2.5 py-1.5 text-[12px] leading-5 text-ink-muted">
                {inputPreview}
              </pre>
            </div>
          )}
          {part.result && (
            <div>
              <div className="mb-0.5 text-[11px] font-medium uppercase tracking-wide text-ink-faint">Output</div>
              <pre className="max-h-72 overflow-auto rounded-md border border-line bg-paper-sunken px-2.5 py-1.5 text-[12px] leading-5 text-ink-muted whitespace-pre-wrap break-words">
                {part.result.slice(0, 4000)}
                {part.result.length > 4000 ? `\n… (${part.result.length - 4000} more chars)` : ""}
              </pre>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/** Orb states that read clearly at the 32px display size — "working" (loose
 *  particle scatter) and "shaping" (thin outline) dissolve into noise, so the
 *  label matcher never selects them. */
const ORB_STATES: readonly OrbState[] = [
  "searching", "solving", "listening",
  "connecting", "weaving", "composing", "breathing",
];

/** Stable string hash — spreads label words across ORB_STATES so the orb
 *  varies as the label cycles. Without it, virtually every whimsical word
 *  falls through the exact-name match to the same constant "weaving" orb. */
function hashLabel(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (Math.imul(31, h) + s.charCodeAt(i)) | 0;
  return Math.abs(h);
}

/** The assistant's avatar slot: the thinking orb while a reply is in
 *  progress, the bare zWork logo once it is done. One fixed 28px slot so
 *  nothing shifts when the orb hands over to the logo. */
function AssistantMark({ orbState }: { orbState: OrbState | null }) {
  // A crew chat answers as that member: their avatar (it animates while working) stands in for orb and logo.
  const member = useApp((s) => {
    const id = s.activeChatId ? s.chats[s.activeChatId]?.crewId : s.newChatCrewId;
    return id ? s.crew.find((m) => m.id === id) : undefined;
  });
  return (
    <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center" aria-hidden="true">
      {member ? (
        <CrewAvatar member={member} size={28} />
      ) : orbState ? (
        // The package's small presets draw sub-pixel dots that vanish at
        // inline scale; the denser 64px design shown at 32px stays legible.
        <ThinkingOrb state={orbState} size={64} style={{ width: 32, height: 32 }} className="shrink-0" />
      ) : (
        <Logo size={18} />
      )}
    </div>
  );
}

/** Orb animation for what the reply is doing right now. */
function orbStateForParts(parts: readonly { kind: string; done?: boolean }[]): OrbState {
  const last = parts[parts.length - 1];
  if (!last) return "weaving";
  if (last.kind === "text") return "composing";
  if (last.kind === "thinking") return "solving";
  if (last.kind === "tool") return last.done ? "weaving" : "searching";
  return "weaving";
}

function WorkingLabel({ status }: { status?: string }) {
  // Cycle through a shuffled pool of whimsical "-ing" words at a slower pace.
  // The backend's `status` string wins if it isn't the generic "Thinking".
  const pool = useMemo(() => shuffled(THINKING_WORDS), []);
  const [idx, setIdx] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setIdx((i) => (i + 1) % pool.length), 5000);
    return () => clearInterval(id);
  }, [pool.length]);

  const generic = !status || status.toLowerCase() === "thinking";
  const label = generic ? pool[idx] : status;

  const words = label.toLowerCase().split(/[^a-z]+/);
  // A word that literally names a state uses it; every other word maps
  // through the hash, so the orb animation changes along with the label.
  const orbState: OrbState =
    ORB_STATES.find((s) => words.includes(s)) ??
    ORB_STATES[hashLabel(label) % ORB_STATES.length];

  return (
    <div className="group flex w-full gap-3 justify-start">
      <AssistantMark orbState={orbState} />
      <div className="min-w-0 flex-1 max-w-[92%] self-center">
        <span
          key={label /* re-fade on word change */}
          className="shimmer-text text-[14px] font-medium text-ink-faint"
        >
          {label}
        </span>
      </div>
    </div>
  );
}

/** Shown when desktop control stopped because macOS hasn't allowed it yet.
 *  The button opens Settings → Computer access, where the two steps live. */
function PermissionRecoveryCard({ message }: { message: string }) {
  const openSettings = useApp((s) => s.openSettings);
  return (
    <div className="mt-2 flex items-start gap-2.5 rounded-xl border border-warning/30 bg-warning/5 px-3 py-2.5">
      <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-warning" />
      <div className="min-w-0 flex-1">
        <div className="text-[13px] font-medium text-ink">Desktop control needs your OK</div>
        <p className="mt-0.5 text-[12px] leading-relaxed text-ink-muted">{message}</p>
        <button
          onClick={() => openSettings("computer")}
          className="ring-focus press mt-2 inline-flex items-center gap-1 rounded-lg border border-line bg-paper-raised px-2.5 py-1 text-[11.5px] font-medium text-ink transition-colors duration-150 ease-smooth hover:bg-state-hover"
        >
          Set up desktop control
        </button>
      </div>
    </div>
  );
}


// ---- Crew group chat: bubbles ----
// Everything below draws a group chat's messages. Normal chats never reach it.

/** Corner radius of a bubble in a stack: 18px, tighter (6px) on the side where it touches its neighbours. */
function bubbleRadius(side: "me" | "them", pos: { first: boolean; last: boolean }): string {
  const top = pos.first ? "18px" : "6px";
  const bottom = pos.last ? "18px" : "6px";
  return side === "them" ? `${top} 18px 18px ${bottom}` : `18px ${top} ${bottom} 18px`;
}

function GroupBubble({ slot, first, last, children, className }: { slot: GroupSlot; first: boolean; last: boolean; children: React.ReactNode; className?: string }) {
  const color = slot.member?.color;
  const style: React.CSSProperties = { borderRadius: bubbleRadius(slot.side, { first, last }) };
  if (slot.side === "them") {
    // The member's colour, kept quiet: a tint of the paper and a hairline, so the text on it stays ink.
    style.backgroundColor = color ? `color-mix(in srgb, ${color} 13%, rgb(var(--paper-raised)))` : undefined;
    style.borderColor = color ? `color-mix(in srgb, ${color} 30%, rgb(var(--line)))` : undefined;
  }
  return (
    <div
      style={style}
      className={cn(
        "w-fit min-w-0 max-w-full break-words px-3.5 py-2 text-[length:var(--message-size,15px)] leading-[1.55]",
        // Code blocks inside a bubble: outer 18px minus the 8px gap.
        "[&_pre]:rounded-[10px]",
        slot.side === "me" ? "bg-ink text-paper" : "border border-line bg-paper-raised text-ink font-[family-name:var(--message-font)]",
        className,
      )}
    >
      {children}
    </div>
  );
}

/** A member's mention in a sent message: their colour as a chip. */
function MentionChip({ member, text, slot }: { member: { color: string }; text: string; slot: GroupSlot }) {
  // Sent bubbles are ink, so the chip's text is made to read on ink.
  const fg = memberInk(member.color, slot.ink);
  return (
    <span className="rounded-full px-1.5 py-px font-medium" style={{ color: fg, backgroundColor: `color-mix(in srgb, ${member.color} 28%, transparent)` }}>
      {text}
    </span>
  );
}

function GroupMessage({
  message,
  slot,
  streaming,
  chatId,
  onRetry,
  onBadResponse,
  onFork,
  onSaveSkill,
  onAddToHome,
  copied,
  onCopied,
}: {
  message: Msg;
  slot: GroupSlot;
  streaming: boolean;
  chatId?: string;
  onRetry?: (id: string) => void;
  onBadResponse?: (id: string) => void;
  onFork?: (id: string) => void;
  onSaveSkill?: () => void;
  onAddToHome?: () => void;
  copied: boolean;
  onCopied: () => void;
}) {
  const arrive = slot.arrive ? "animate-bubble-in motion-reduce:animate-none" : "";
  const startEditMessage = useApp((s) => s.startEditMessage);
  const beingEdited = useApp((s) => s.editing?.messageId === message.id);
  const barClass =
    "absolute top-0 z-10 flex items-center gap-0.5 whitespace-nowrap rounded-lg border border-line bg-paper-raised p-0.5 opacity-0 shadow-xs transition-opacity duration-[140ms] ease-out focus-within:opacity-100 group-hover:opacity-100";

  if (slot.side === "me") {
    const attachments = message.attachments ?? [];
    const parts = parseMentions(message.content.trim(), slot.members);
    return (
      <div className={cn("sel-hug group flex w-full flex-col items-end", arrive)}>
        {attachments.length > 0 && (
          <div className="mb-1 flex max-w-[78%] flex-wrap justify-end gap-2">
            {attachments.map((a, i) => (
              <AttachmentChip key={`${message.id}-att-${i}`} name={a.name} kind={a.kind} size={a.size} src={a.previewUrl ?? a.dataUrl} large />
            ))}
          </div>
        )}
        <div className={cn("relative max-w-[min(66%,520px)] min-w-0 transition-opacity", beingEdited && "opacity-60")}>
          <GroupBubble slot={slot} first={slot.first} last={slot.last} className={cn("whitespace-pre-wrap", beingEdited && "outline-dashed outline-1 outline-line-strong")}>
            <span className="sel-text">
              {parts.map((p, i) => ("member" in p ? <MentionChip key={i} member={p.member} text={p.text} slot={slot} /> : <span key={i}>{p.text}</span>))}
            </span>
          </GroupBubble>
          {/* Beside the bubble, never over it. */}
          <div className={cn(barClass, "right-full mr-2")}>
            {!streaming && !beingEdited && (
              <IconButton icon={<Edit2 className="h-3.5 w-3.5" />} label="Edit message" size="sm" onClick={() => startEditMessage(message.id)} />
            )}
            <span className="mx-1 shrink-0 text-[11px] text-ink-faint">{beingEdited ? "Editing below" : formatTime(message.createdAt)}</span>
          </div>
        </div>
      </div>
    );
  }

  const parts = message.parts;
  const lastPartIdx = parts.length - 1;
  const hasProcess = parts.some((p) => p.kind === "thinking" || p.kind === "narration" || (p.kind === "tool" && !isCardPart(p)));
  // Each text part becomes short bubbles, split at paragraph breaks.
  const bubbles: { key: string; text: string; live: boolean }[] = [];
  parts.forEach((part, i) => {
    if (part.kind !== "text" || !part.text.trim()) return;
    // Models sometimes copy the "Name:" label other members' lines carry; the avatar already says who it is.
    const own = slot.member?.name;
    const text = bubbles.length === 0 && own ? part.text.replace(new RegExp(`^\\s*${own.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}:\\s*`, "i"), "") : part.text;
    if (!text.trim()) return;
    const chunks = splitBubbles(text);
    chunks.forEach((text, k) => bubbles.push({ key: `${i}-${k}`, text, live: streaming && i === lastPartIdx && k === chunks.length - 1 }));
  });
  const extras = parts.some((p) => (p.kind === "tool" && p.tool === "generate_image") || p.kind === "permission_recovery") || (chatId && cardsIn(parts).length > 0);
  const name = slot.member?.name ?? "A former member";
  const ink = memberInk(slot.member?.color, slot.paper);
  // Someone on another computer, or their crew: what they wrote is theirs, so no regenerate, fork or feedback here.
  const remote = !!message.speaker?.startsWith(ROOM_PREFIX);

  return (
    <div className={cn("group relative flex w-full items-start gap-2.5", arrive)}>
      <div className="mt-0.5 w-7 shrink-0" aria-hidden={!slot.first}>
        {slot.first &&
          (slot.member ? (
            <CrewAvatar member={slot.member} size={28} />
          ) : (
            <span className="flex h-7 w-7 items-center justify-center rounded-full border border-line bg-paper-sunken text-[12px] font-semibold text-ink-muted">?</span>
          ))}
      </div>
      <div className="relative flex min-w-0 max-w-[min(66%,520px)] flex-col items-start gap-0.5">
        {slot.first && (
          <p className="mb-0.5 truncate text-[12px] font-semibold leading-4" style={{ color: ink }}>
            {name}
          </p>
        )}
        {message.backupNote && (
          <p className="mb-1 flex items-start gap-1.5 text-[12px] leading-5 text-ink-muted">
            <ArrowRightLeft className="mt-[3px] h-3.5 w-3.5 shrink-0" aria-hidden />
            <span className="min-w-0">{message.backupNote}</span>
          </p>
        )}
        {hasProcess && (
          <div className="mb-1 w-full text-[length:var(--message-size,15px)]">
            <ProcessPanel parts={parts} streaming={streaming} lastPartIdx={lastPartIdx} chatId={chatId} messageId={message.id} compact />
          </div>
        )}
        {bubbles.map((b, i) => (
          <GroupBubble key={b.key} slot={slot} first={slot.first && i === 0} last={slot.last && i === bubbles.length - 1 && !extras}>
            {b.live ? <TypewriterText text={b.text} active /> : <AssistantMarkdown content={b.text} />}
          </GroupBubble>
        ))}
        {extras && (
          <div className="mt-1 w-full">
            {parts.map((p) => (p.kind === "tool" && p.tool === "generate_image" ? <ImageCard key={`img-${p.id}`} part={p} /> : null))}
            {chatId && cardsIn(parts).map((p) => <ActionCard key={`card-${p.card.id}`} card={p.card} chatId={chatId} />)}
            {parts.filter((p): p is Extract<MessagePart, { kind: "permission_recovery" }> => p.kind === "permission_recovery").map((r) => <PermissionRecoveryCard key={r.id} message={r.message} />)}
          </div>
        )}
        {!streaming && (
          <div className={cn(barClass, "left-full ml-2")}>
            <IconButton
              icon={copied ? <CheckIcon className="h-3.5 w-3.5 text-success" /> : <Copy />}
              label={copied ? "Copied" : "Copy"}
              size="sm"
              onClick={() => {
                navigator.clipboard.writeText(writtenOut(message.content)).catch(() => {});
                onCopied();
              }}
            />
            {!remote && (
              <>
                {onRetry && <IconButton icon={<RefreshCcw />} label="Regenerate" size="sm" onClick={() => onRetry(message.id)} />}
                <IconButton icon={<GitFork className="h-3.5 w-3.5" />} label="Fork from here" size="sm" onClick={() => onFork?.(message.id)} />
                {onSaveSkill && <IconButton icon={<BookmarkPlus className="h-3.5 w-3.5" />} label="Save as a skill" size="sm" onClick={onSaveSkill} />}
                {onAddToHome && <IconButton icon={<LayoutDashboard className="h-3.5 w-3.5" />} label="Add to Home" size="sm" onClick={onAddToHome} />}
                <IconButton
                  icon={<ThumbsDown className={cn(message.feedback === "bad" && "text-error fill-error/20")} />}
                  label={message.feedback === "bad" ? "Feedback logged" : "Bad response"}
                  size="sm"
                  active={message.feedback === "bad"}
                  onClick={() => onBadResponse?.(message.id)}
                />
              </>
            )}
            <span className="mx-1 shrink-0 text-[11px] text-ink-faint">{formatTime(message.createdAt)}</span>
          </div>
        )}
      </div>
    </div>
  );
}
