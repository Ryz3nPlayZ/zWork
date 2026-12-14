import { useCallback, useEffect, useState } from "react";
import { Download, Loader2, Plus, RefreshCw, Server, Trash2 } from "lucide-react";
import { api, type McpDiscoverySource, type McpServer } from "../lib/api";
import { cn } from "../lib/cn";
import {
  Badge,
  Button,
  Dialog,
  EmptyState,
  Field,
  IconTile,
  inputClass,
  ListGroup,
  ListRow,
  RowIconButton,
  SectionHeading,
  Segmented,
  Switch,
} from "./page/Page";

/**
 * Custom servers (MCP): any Model Context Protocol server, a local command
 * (`npx …`, `uvx …`), a remote URL, or a JSON snippet pasted from a README,
 * plus one-click import of servers already set up in Claude, Cursor, VS Code,
 * Windsurf, opencode, Gemini CLI or Codex.
 */
export function McpConnectors({
  confirm,
}: {
  confirm: (o: { title: string; body?: string; confirmLabel: string }) => Promise<boolean>;
}) {
  const [servers, setServers] = useState<McpServer[] | null>(null);
  const [sources, setSources] = useState<McpDiscoverySource[]>([]);
  const [adding, setAdding] = useState(false);
  const [importing, setImporting] = useState<McpDiscoverySource | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setServers((await api.mcpServers()).servers);
    } catch {
      setServers([]);
    }
  }, []);

  const refreshSources = useCallback(async () => {
    try {
      setSources((await api.mcpDiscover()).sources);
    } catch {
      setSources([]);
    }
  }, []);

  useEffect(() => {
    void refresh();
    void refreshSources();
  }, [refresh, refreshSources]);

  // Poll while anything is still starting up.
  const pending = servers?.some((s) => s.state === "connecting" || (s.enabled && s.state === "idle"));
  useEffect(() => {
    if (!pending) return;
    const t = window.setInterval(() => void refresh(), 1500);
    return () => window.clearInterval(t);
  }, [pending, refresh]);

  async function act(name: string, fn: () => Promise<unknown>) {
    setBusy(name);
    try {
      await fn();
    } finally {
      setBusy(null);
      await refresh();
    }
  }

  async function remove(name: string) {
    const ok = await confirm({
      title: `Remove ${name}?`,
      body: "zWork will stop using this server and forget its settings.",
      confirmLabel: "Remove",
    });
    if (!ok) return;
    await act(name, () => api.mcpRemove(name));
    await refreshSources();
  }

  const importable = sources.filter((s) => s.servers.some((x) => !x.already_added));

  return (
    <section>
      <SectionHeading
        title="Custom servers"
        count={servers?.length || undefined}
        className="mt-10"
        description={
          <>
            Some apps offer a way for AI assistants to connect to them (an MCP server). If an app&rsquo;s help page
            gives you one, add it here and zWork can use that app too.
          </>
        }
        action={
          <div className="flex items-center gap-1">
            <RowIconButton label="Refresh servers" onClick={() => void refresh()}>
              <RefreshCw />
            </RowIconButton>
            <Button icon={<Plus />} onClick={() => setAdding(true)}>
              Add server
            </Button>
          </div>
        }
      />

      {importable.length > 0 && (
        <div className="mb-3 flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[12.5px] text-ink-muted">
          <Download className="h-3.5 w-3.5" />
          <span>Found servers in</span>
          {importable.map((src) => (
            <button
              key={src.id}
              type="button"
              onClick={() => setImporting(src)}
              className="press ring-focus rounded-full border border-line bg-paper px-2.5 py-0.5 font-medium text-ink transition-colors hover:border-line-strong"
            >
              {src.label}
              <span className="ml-1 font-normal text-ink-faint">{src.servers.filter((x) => !x.already_added).length}</span>
            </button>
          ))}
        </div>
      )}

      {servers === null ? (
        <div className="flex h-20 items-center justify-center text-ink-muted">
          <Loader2 className="h-4 w-4 animate-spin" />
        </div>
      ) : servers.length === 0 ? (
        <EmptyState
          compact
          icon={<Server />}
          title="No custom servers yet"
          body="Paste a server's setup text from its help page, or bring over servers you use in other AI apps."
          action={
            <Button icon={<Plus />} onClick={() => setAdding(true)}>
              Add server
            </Button>
          }
        />
      ) : (
        <ListGroup>
          {servers.map((s) => (
            <ServerRow
              key={s.name}
              server={s}
              busy={busy === s.name}
              open={expanded === s.name}
              onToggleOpen={() => setExpanded(expanded === s.name ? null : s.name)}
              onToggleEnabled={() => void act(s.name, () => api.mcpSetEnabled(s.name, !s.enabled))}
              onRetry={() => void act(s.name, () => api.mcpConnect(s.name))}
              onRemove={() => void remove(s.name)}
            />
          ))}
        </ListGroup>
      )}

      {adding && (
        <AddDialog
          onClose={() => setAdding(false)}
          onAdded={() => {
            void refresh();
            void refreshSources();
          }}
        />
      )}
      {importing && (
        <ImportDialog
          source={importing}
          onClose={() => setImporting(null)}
          onImported={() => {
            void refresh();
            void refreshSources();
          }}
        />
      )}
    </section>
  );
}

function ServerRow({
  server: s,
  busy,
  open,
  onToggleOpen,
  onToggleEnabled,
  onRetry,
  onRemove,
}: {
  server: McpServer;
  busy: boolean;
  open: boolean;
  onToggleOpen: () => void;
  onToggleEnabled: () => void;
  onRetry: () => void;
  onRemove: () => void;
}) {
  const starting = s.state === "connecting" || busy;
  const failed = s.state === "error" && !!s.error;
  return (
    <ListRow
      icon={
        <IconTile tone={failed ? "error" : "neutral"}>
          <Server />
        </IconTile>
      }
      title={s.name}
      meta={<span className="font-mono text-[11.5px]">{s.target}</span>}
      muted={!s.enabled}
      onClick={onToggleOpen}
      expanded={open || failed}
      actions={
        <RowIconButton label={`Remove ${s.name}`} onClick={onRemove} className="hover:text-error">
          <Trash2 />
        </RowIconButton>
      }
      trailing={
        <>
          {s.state === "connected" && !starting && (
            <span>
              {s.tools.length} tool{s.tools.length === 1 ? "" : "s"}
            </span>
          )}
          <ServerBadge state={s.state} starting={starting} />
          <Switch
            checked={s.enabled}
            disabled={busy}
            label={s.enabled ? `Turn off ${s.name}` : `Turn on ${s.name}`}
            onChange={onToggleEnabled}
          />
        </>
      }
    >
      <div className="space-y-3">
        {failed && (
          <div className="flex items-start gap-3 rounded-xl border border-error/20 bg-error/5 px-3 py-2">
            <pre className="min-w-0 flex-1 whitespace-pre-wrap break-words font-sans text-[12px] leading-relaxed text-error">
              {s.error}
            </pre>
            <Button onClick={onRetry} disabled={busy} className="h-7">
              {busy ? <Loader2 className="animate-spin" /> : "Retry"}
            </Button>
          </div>
        )}
        {open && (
          <>
            {s.server_name && (
              <div className="text-[12px] text-ink-muted">
                {s.server_name}
                {s.server_version ? ` ${s.server_version}` : ""} · {s.transport === "stdio" ? "runs on this computer" : "remote"}
              </div>
            )}
            {s.tools.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {s.tools.map((t) => (
                  <span
                    key={t.name}
                    title={t.read_only ? t.description : `${t.description ?? ""}\n\nAsks before running.`.trim()}
                    className={cn(
                      "rounded-md border px-2 py-0.5 font-mono text-[11px]",
                      t.read_only ? "border-line bg-paper text-ink-soft" : "border-warning/30 bg-warning/5 text-ink-soft",
                    )}
                  >
                    {t.name}
                  </span>
                ))}
              </div>
            )}
            {s.tools.some((t) => !t.read_only) && (
              <p className="text-[11.5px] text-ink-muted">
                zWork asks before running the highlighted tools, since they can make changes.
              </p>
            )}
            {s.enabled && s.state !== "error" && (
              <Button onClick={onRetry} disabled={busy} className="h-7">
                Reconnect
              </Button>
            )}
          </>
        )}
      </div>
    </ListRow>
  );
}

function ServerBadge({ state, starting }: { state: McpServer["state"]; starting: boolean }) {
  if (starting) {
    return (
      <span className="inline-flex items-center gap-1 text-ink-muted">
        <Loader2 className="h-3 w-3 animate-spin" />
        Starting
      </span>
    );
  }
  if (state === "connected") return <Badge tone="success">Connected</Badge>;
  if (state === "error") return <Badge tone="error">Can&rsquo;t connect</Badge>;
  if (state === "disabled") return <Badge>Off</Badge>;
  return <Badge>Waiting</Badge>;
}

// ── Add ─────────────────────────────────────────────────────────────────────

type AddMode = "command" | "url" | "paste";

/** Split a command line on whitespace, honouring single/double quotes. */
function splitCommandLine(line: string): string[] {
  const out: string[] = [];
  let cur = "";
  let quote: string | null = null;
  let has = false;
  for (const ch of line.trim()) {
    if (quote) {
      if (ch === quote) quote = null;
      else cur += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      has = true;
    } else if (/\s/.test(ch)) {
      if (cur || has) out.push(cur);
      cur = "";
      has = false;
    } else {
      cur += ch;
    }
  }
  if (cur || has) out.push(cur);
  return out;
}

/** `KEY=value` / `Header: value` lines → object. */
function parsePairs(text: string, sep: "=" | ":"): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const i = line.indexOf(sep);
    if (i <= 0) continue;
    const k = line.slice(0, i).trim();
    if (k) out[k] = line.slice(i + 1).trim();
  }
  return out;
}

/** A readable default name from a package or host. */
function suggestName(mode: AddMode, commandLine: string, url: string): string {
  const clean = (s: string) =>
    s
      .toLowerCase()
      .replace(/^@[^/]+\//, "")
      .replace(/^(mcp-server-|server-)|(-mcp-server|-mcp|-server)$/g, "")
      .replace(/[^a-z0-9_-]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 40);
  if (mode === "url") {
    try {
      const host = new URL(url).hostname.replace(/^(www|mcp|api)\./, "");
      return clean(host.split(".")[0] ?? "");
    } catch {
      return "";
    }
  }
  // `npx -y @scope/pkg ~/dir` → the first positional that isn't a path.
  const [cmd, ...rest] = splitCommandLine(commandLine);
  const launchers = new Set(["npx", "uvx", "bunx", "pnpx", "node", "python", "python3", "uv", "run", "docker", "deno"]);
  const pkg =
    rest.find((p) => !p.startsWith("-") && !launchers.has(p) && !/^[~./]/.test(p)) ??
    (cmd ? cmd.split("/").pop() : "");
  return clean((pkg ?? "").replace(/(.)@[^/@]*$/, "$1")); // drop `@version`
}

function AddDialog({ onClose, onAdded }: { onClose: () => void; onAdded: () => void }) {
  const [mode, setMode] = useState<AddMode>("paste");
  const [name, setName] = useState("");
  const [commandLine, setCommandLine] = useState("");
  const [env, setEnv] = useState("");
  const [url, setUrl] = useState("");
  const [headers, setHeaders] = useState("");
  const [paste, setPaste] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    setError(null);
    let body: Parameters<typeof api.mcpAdd>[0];
    if (mode === "paste") {
      if (!paste.trim()) return setError("Paste the setup text from the app's instructions.");
      body = { paste };
    } else {
      const finalName = (name.trim() || suggestName(mode, commandLine, url)).replace(/[^A-Za-z0-9_-]+/g, "-");
      if (!finalName) return setError("Give this connector a name.");
      if (mode === "command") {
        const [command, ...args] = splitCommandLine(commandLine);
        if (!command) return setError("Enter the program that starts it.");
        body = { name: finalName, config: { command, args, env: parsePairs(env, "=") } };
      } else {
        if (!/^https?:\/\//i.test(url.trim())) return setError("Enter the full web address (https://…).");
        body = { name: finalName, config: { url: url.trim(), headers: parsePairs(headers, ":") } };
      }
    }
    setSaving(true);
    try {
      const res = await api.mcpAdd(body);
      if (res.error) return setError(res.error);
      onAdded();
      const failed = res.results?.filter((r) => !r.ok) ?? [];
      if (failed.length) {
        setError(`Saved, but couldn't connect to ${failed.map((f) => `${f.name}: ${f.error}`).join("\n")}`);
        return;
      }
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog
      title="Add a connector"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{error?.startsWith("Saved") ? "Done" : "Cancel"}</Button>
          <Button variant="primary" disabled={saving} onClick={() => void submit()}>
            {saving && <Loader2 className="animate-spin" />}
            {saving ? "Connecting…" : "Add"}
          </Button>
        </>
      }
    >
      <Segmented
        label="How to add the server"
        value={mode}
        onChange={setMode}
        options={[
          { value: "paste", label: "Paste setup" },
          { value: "command", label: "Program" },
          { value: "url", label: "Web address" },
        ]}
      />

      {mode === "paste" && (
        <Field label="Setup text" hint="Most instructions include a block of text for Claude, Cursor or VS Code. Paste it as is.">
          <textarea
            value={paste}
            onChange={(e) => setPaste(e.target.value)}
            rows={9}
            spellCheck={false}
            placeholder={'{\n  "mcpServers": {\n    "filesystem": {\n      "command": "npx",\n      "args": ["-y", "@modelcontextprotocol/server-filesystem", "~/Documents"]\n    }\n  }\n}'}
            className={cn(inputClass, "font-mono text-[12px] leading-relaxed")}
          />
        </Field>
      )}

      {mode !== "paste" && (
        <>
          <Field label="Name" htmlFor="mcp-add-name">
            <input
              id="mcp-add-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={suggestName(mode, commandLine, url) || "my-connector"}
              className={inputClass}
            />
          </Field>
          {mode === "command" ? (
            <>
              <Field label="Program to run" htmlFor="mcp-add-command">
                <input
                  id="mcp-add-command"
                  value={commandLine}
                  onChange={(e) => setCommandLine(e.target.value)}
                  spellCheck={false}
                  placeholder="npx -y @modelcontextprotocol/server-filesystem ~/Documents"
                  className={cn(inputClass, "font-mono text-[12px]")}
                />
              </Field>
              <Field label="Extra settings" hint="One name=value per line.">
                <textarea
                  value={env}
                  onChange={(e) => setEnv(e.target.value)}
                  rows={3}
                  spellCheck={false}
                  placeholder="API_KEY=…"
                  className={cn(inputClass, "font-mono text-[12px]")}
                />
              </Field>
            </>
          ) : (
            <>
              <Field label="Web address" htmlFor="mcp-add-url">
                <input
                  id="mcp-add-url"
                  value={url}
                  onChange={(e) => setUrl(e.target.value)}
                  spellCheck={false}
                  placeholder="https://example.com/mcp"
                  className={cn(inputClass, "font-mono text-[12px]")}
                />
              </Field>
              <Field label="Headers" optional hint="One Name: value per line.">
                <textarea
                  value={headers}
                  onChange={(e) => setHeaders(e.target.value)}
                  rows={2}
                  spellCheck={false}
                  placeholder="Authorization: Bearer …"
                  className={cn(inputClass, "font-mono text-[12px]")}
                />
              </Field>
            </>
          )}
        </>
      )}

      {error && (
        <pre className="whitespace-pre-wrap break-words rounded-xl border border-error/20 bg-error/5 px-3 py-2 font-sans text-[12px] leading-relaxed text-error">
          {error}
        </pre>
      )}
    </Dialog>
  );
}

// ── Import ──────────────────────────────────────────────────────────────────

function ImportDialog({
  source,
  onClose,
  onImported,
}: {
  source: McpDiscoverySource;
  onClose: () => void;
  onImported: () => void;
}) {
  const candidates = source.servers.filter((s) => !s.already_added);
  const [picked, setPicked] = useState<Set<string>>(() => new Set(candidates.map((c) => c.name)));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    setSaving(true);
    setError(null);
    try {
      const res = await api.mcpImport(source.id, [...picked]);
      if (!res.success) return setError(res.error ?? "Import failed.");
      onImported();
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog
      title={`Import from ${source.label}`}
      description={`These servers are set up in ${source.label}. zWork copies their settings; ${source.label} is not changed.`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={saving || picked.size === 0} onClick={() => void submit()}>
            {saving && <Loader2 className="animate-spin" />}
            Import {picked.size}
          </Button>
        </>
      }
    >
      <ul className="divide-y divide-line rounded-xl border border-line">
        {candidates.map((c) => (
          <li key={c.name}>
            <label className="flex cursor-pointer items-center gap-3 px-3 py-2.5">
              <input
                type="checkbox"
                checked={picked.has(c.name)}
                onChange={(e) => {
                  const next = new Set(picked);
                  if (e.target.checked) next.add(c.name);
                  else next.delete(c.name);
                  setPicked(next);
                }}
                className="h-4 w-4 accent-[rgb(var(--accent))]"
              />
              <div className="min-w-0">
                <div className="text-[13px] font-medium text-ink">{c.name}</div>
                <div className="truncate font-mono text-[11px] text-ink-muted">{c.target}</div>
              </div>
            </label>
          </li>
        ))}
      </ul>
      {error && <p className="text-[12px] text-error">{error}</p>}
    </Dialog>
  );
}
