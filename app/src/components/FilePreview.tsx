// A file the agent made, previewed in the app: a picture, Markdown, a table
// (CSV/TSV) or plain text. Open hands it to the user's own app; anything the
// preview can't show (Word, Excel, slides, PDF, web pages) opens there directly.
import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { ExternalLink, FolderOpen } from "lucide-react";
import { api } from "../lib/api";
import { parseDelimited } from "../lib/delimited";
import { Button, Dialog } from "./page/Page";

// Lazy: Message imports FileChip, which imports this.
const AssistantMarkdown = lazy(() => import("./Message").then((m) => ({ default: m.AssistantMarkdown })));

export type PreviewKind = "image" | "markdown" | "table" | "text";

const KINDS: Record<string, PreviewKind> = {
  png: "image", jpg: "image", jpeg: "image", webp: "image", gif: "image", svg: "image",
  md: "markdown", markdown: "markdown",
  csv: "table", tsv: "table",
  txt: "text", log: "text", json: "text",
};

export function previewKind(name: string): PreviewKind | null {
  return KINDS[name.split(".").pop()?.toLowerCase() ?? ""] ?? null;
}

const MAX_ROWS = 500;
const MAX_CHARS = 200_000;

export function FilePreview({ path, blob, onClose }: { path: string; blob: Blob; onClose: () => void }) {
  const name = path.split(/[\\/]/).pop() || path;
  const kind = previewKind(name);
  const [text, setText] = useState<string | null>(null);
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (kind === "image") {
      const u = URL.createObjectURL(blob);
      setUrl(u);
      return () => URL.revokeObjectURL(u);
    }
    void blob.text().then(setText);
  }, [blob, kind]);

  const rows = useMemo(
    () => (kind === "table" && text !== null ? parseDelimited(text, name.toLowerCase().endsWith(".tsv") ? "\t" : ",", MAX_ROWS + 1) : []),
    [kind, text, name],
  );
  const cut = kind === "table" ? rows.length > MAX_ROWS : (text?.length ?? 0) > MAX_CHARS;
  const shown = text === null ? null : text.slice(0, MAX_CHARS);

  const open = (reveal: boolean) => {
    setError(null);
    api.openFile(path, reveal).catch((e) => setError(e instanceof Error ? e.message : String(e)));
  };

  let body;
  if (kind === "image") {
    body = url && <img src={url} alt={name} className="mx-auto block max-h-[65vh] max-w-full rounded-lg object-contain" />;
  } else if (shown === null) {
    body = null;
  } else if (kind === "markdown") {
    body = (
      <div className="text-[13.5px]">
        <Suspense fallback={null}>
          <AssistantMarkdown content={shown} />
        </Suspense>
      </div>
    );
  } else if (kind === "table") {
    const [head = [], ...rest] = rows.slice(0, MAX_ROWS);
    body = (
      <div className="overflow-auto rounded-lg border border-line">
        <table className="w-full border-collapse text-left text-[12.5px] tabular-nums">
          <thead className="sticky top-0 bg-paper-sunken">
            <tr>
              {head.map((h, i) => (
                <th key={i} className="whitespace-nowrap border-b border-line px-2.5 py-1.5 font-semibold text-ink">
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rest.map((r, i) => (
              <tr key={i} className="border-b border-line-soft last:border-0">
                {r.map((c, j) => (
                  <td key={j} className="max-w-[320px] truncate px-2.5 py-1.5 text-ink-soft" title={c}>
                    {c}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  } else {
    body = <pre className="whitespace-pre-wrap break-words font-mono text-[12px] leading-relaxed text-ink-soft">{shown}</pre>;
  }

  return createPortal(
    <Dialog
      title={name}
      width={760}
      onClose={onClose}
      footer={
        <>
          {error && (
            <p role="alert" className="mr-auto text-[12px] text-ink-muted">
              {error}
            </p>
          )}
          <Button icon={<FolderOpen />} onClick={() => open(true)}>
            Show in folder
          </Button>
          <Button variant="primary" icon={<ExternalLink />} onClick={() => open(false)}>
            Open
          </Button>
        </>
      }
    >
      {body}
      {cut && (
        <p className="text-[12px] text-ink-muted">
          {kind === "table" ? `Showing the first ${MAX_ROWS} rows.` : "Showing the start of the file."} Open it to see the rest.
        </p>
      )}
    </Dialog>,
    document.body,
  );
}
