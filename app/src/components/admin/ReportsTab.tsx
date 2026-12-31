import { useState } from "react";
import { Badge, Button, SearchField, type Tone } from "../page/Page";
import { DataTable, TabStatus, TabToolbar, type ApiFetch, useAdminData } from "./shared";
import { formatDate, formatRelative } from "./format";

interface Report {
  code: string;
  kind: "problem" | "reply" | "logs";
  email: string | null;
  app_version: string | null;
  os: string | null;
  /** The person's words; null when only logs were sent. */
  report: { note?: string; email?: string; where?: string; reason?: string; reply?: string; model?: string } | null;
  created_at: string;
}

const KIND: Record<Report["kind"], { label: string; tone: Tone }> = {
  problem: { label: "Problem", tone: "warning" },
  reply: { label: "Reply", tone: "error" },
  logs: { label: "Logs only", tone: "neutral" },
};

const REASON: Record<string, string> = { harmful: "Harmful", wrong: "Wrong", other: "Something else" };

const WHERE: Record<string, string> = { "sign-in": "the sign-in screen", crash: "a crashed page", offline: "zWork without its engine" };

/** The address to answer: the one they left, or their account's. */
const from = (r: Report) => r.report?.email || r.email;

const words = (r: Report) => {
  const { reason, note } = r.report ?? {};
  return [reason && (REASON[reason] ?? reason), note].filter(Boolean).join(": ");
};

/** The log files of one report, read only when asked for: they can be over a megabyte. */
function Logs({ code, apiFetch }: { code: string; apiFetch: ApiFetch }) {
  const [files, setFiles] = useState<{ name: string; text: string }[] | null>(null);
  const [error, setError] = useState("");
  if (!files) {
    return (
      <div className="flex items-center gap-2">
        <Button
          onClick={() => {
            setError("");
            apiFetch<{ files: { name: string; text: string }[] }>(`/api/admin/log-reports/${code}`)
              .then((r) => setFiles(r.files.filter((f) => f.name !== "problem.json")))
              .catch((e) => setError(e instanceof Error ? e.message : String(e)));
          }}
        >
          Show logs
        </Button>
        {error && <span role="alert" className="text-ink">{error}</span>}
      </div>
    );
  }
  if (files.length === 0) return <p>No logs came with it.</p>;
  return (
    <>
      {files.map((f) => (
        <div key={f.name}>
          <p className="mb-1 font-mono text-[11px]">{f.name}</p>
          <pre className="max-h-72 overflow-auto rounded-lg border border-line bg-paper p-2 font-mono text-[11px] text-ink">{f.text}</pre>
        </div>
      ))}
    </>
  );
}

export function ReportsTab({ apiFetch, refreshKey }: { apiFetch: ApiFetch; refreshKey: number }) {
  const { data, loading, error, reload } = useAdminData<{ reports: Report[] }>(apiFetch, "/api/admin/reports", refreshKey);
  const [q, setQ] = useState("");
  if (!data) return <TabStatus loading={loading} error={error} onRetry={reload} />;

  const needle = q.trim().toLowerCase();
  const rows = data.reports.filter((r) => [r.code, r.email, r.report?.email, words(r), r.report?.reply].some((v) => v?.toLowerCase().includes(needle)));
  return (
    <div className="space-y-4">
      {data.reports.length >= 5 && <TabToolbar right={<SearchField value={q} onChange={setQ} placeholder="Search code, person, words" />} />}
      <DataTable
        rows={rows}
        rowKey={(r) => r.code}
        defaultSort={{ key: "created_at", dir: "desc" }}
        empty={data.reports.length === 0 ? "Nobody has reported anything in the last 30 days." : "No reports match."}
        expand={(r) => (
          <div className="grid max-w-[600px] gap-3 pt-1 text-[12px] text-ink-muted">
            <p>
              {formatDate(r.created_at)}, code <span className="select-text font-mono text-ink">{r.code}</span>
              {r.report?.model && <>, model {r.report.model}</>}
              {WHERE[r.report?.where ?? ""] && <>, sent from {WHERE[r.report?.where ?? ""]}</>}
            </p>
            {r.report?.note && <p className="whitespace-pre-wrap break-words text-[13px] leading-relaxed text-ink">{r.report.note}</p>}
            {r.report?.reply && (
              <div>
                <p className="mb-1">The reply</p>
                <p className="max-h-72 overflow-auto whitespace-pre-wrap break-words rounded-lg border border-line bg-paper p-3 text-[12.5px] leading-relaxed text-ink">
                  {r.report.reply}
                </p>
              </div>
            )}
            {from(r) && (
              <p>
                <a
                  href={`mailto:${from(r)}?subject=${encodeURIComponent(`Your zWork report ${r.code}`)}`}
                  className="ring-focus rounded text-ink underline underline-offset-2"
                >
                  Answer {from(r)}
                </a>
              </p>
            )}
            {r.kind !== "reply" && <Logs code={r.code} apiFetch={apiFetch} />}
          </div>
        )}
        columns={[
          {
            key: "created_at",
            label: "When",
            value: (r) => Date.parse(r.created_at),
            render: (r) => (
              <span className="whitespace-nowrap" title={formatDate(r.created_at)}>
                {formatRelative(r.created_at)}
              </span>
            ),
          },
          { key: "kind", label: "About", render: (r) => <Badge tone={KIND[r.kind].tone}>{KIND[r.kind].label}</Badge> },
          {
            key: "words",
            label: "What they said",
            value: words,
            render: (r) => <span className="block max-w-[220px] truncate text-ink" title={words(r)}>{words(r) || "—"}</span>,
          },
          { key: "email", label: "Who", render: (r) => from(r) || "Not signed in" },
          { key: "app_version", label: "Version", value: (r) => `${r.app_version ?? "?"} ${r.os ?? ""}` },
        ]}
      />
    </div>
  );
}
