/**
 * zWork backend client.
 *
 * In `vite dev`, requests to `/api/*` are proxied to :8787 by Vite.
 * In a bundled Tauri app, the frontend is served from `tauri://`, so we must
 * rewrite `/api/*` to an absolute `http://127.0.0.1:8787/api/*`. The Tauri
 * Rust side launches the backend on that port at app startup.
 *
 * In web mode (app.tryzwork.app), Caddy proxies `/api/*` to the Axum cloud API.
 */
import { invoke } from "@tauri-apps/api/core";
import packageJson from "../../package.json";
import { isDemoMode } from "./preview";
import { isMacOS } from "./platform";

const IS_TAURI =
  typeof window !== "undefined" &&
  // Tauri v2 exposes this; keep broad checks for v1 fallback too.
  (!!(window as any).__TAURI_INTERNALS__ ||
    !!(window as any).__TAURI__ ||
    (window.location && window.location.protocol === "tauri:"));

/** True when running as a web app (not Tauri, not a local vite dev server on any port). */
export const IS_WEB =
  typeof window !== "undefined" &&
  !IS_TAURI &&
  // The Chrome side panel is part of the desktop app, reached through it.
  window.location.protocol !== "chrome-extension:" &&
  !["localhost", "127.0.0.1"].includes(window.location.hostname);

const APP_VERSION = packageJson.version ?? "unknown";

function clientPlatform(): string {
  if (typeof window === "undefined") return "server";
  if (IS_TAURI) return "desktop";
  const nav = window.navigator as any;
  if (nav?.userAgentData?.platform) return nav.userAgentData.platform;
  return nav?.platform ?? "web";
}

function clientHeaders(): Record<string, string> {
  return {
    "x-zwork-app-version": APP_VERSION,
    "x-zwork-os": clientPlatform(),
  };
}

let sidecarTokenPromise: Promise<string> | null = null;

/** Per-run token authenticating requests to the local sidecar. Minted by the
 *  Tauri host at launch; the sidecar rejects requests without it. Cached after
 *  the first fetch. Resolves to "" outside Tauri (browser dev / web mode talk
 *  to other backends that don't require it). */
function getSidecarToken(): Promise<string> {
  if (!sidecarTokenPromise) {
    sidecarTokenPromise = IS_TAURI
      ? invoke<string>("get_sidecar_token").catch(() => "")
      : Promise.resolve("");
  }
  return sidecarTokenPromise;
}

// The web app calls api.tryzwork.app directly: the Better Auth session cookie
// is scoped to that host, so same-origin calls from app.tryzwork.app arrive
// without it and 401.
const API_BASE = IS_TAURI ? "http://127.0.0.1:8787" : IS_WEB ? "https://api.tryzwork.app" : "";

/** Sends the session cookie on the web app's cross-origin API calls. */
const WEB_CREDENTIALS: RequestInit = IS_WEB ? { credentials: "include" } : {};

/** One progress record from Ollama's /api/pull stream. */
/** What a skill pack install did: the skills added and the ones that weren't. */
export interface PackResult {
  added: string[];
  failed: { name: string; error: string }[];
}

export interface OllamaPullProgress {
  status: string; // "pulling manifest", "downloading", "verifying", "success", "error"
  digest?: string;
  total?: number;
  completed?: number;
  error?: string;
}

function u(path: string): string {
  // `path` always starts with "/api/..."
  return API_BASE + path;
}

/** One saved memory: a Markdown file in the memory folder (docs/MEMORY.md). */
export interface MemoryEntry {
  /** Path inside the memory folder without `.md`, e.g. `meetings/weekly-sync`. */
  id: string;
  title: string;
  /** fact, preference, person, decision, plan, meeting… */
  kind: string;
  tags: string[];
  /** Who saved it: you, chat, scheduled job, meeting, earlier memory. */
  source: string;
  created: string;
  updated: string;
  body: string;
  links: string[];
}

export interface ApiMessage {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  created_at: number;
  /** In a group chat: the crew member who wrote this reply. */
  speaker?: string;
  activities?: Array<{
    id: string;
    label: string;
    icon?: string;
    done: boolean;
  }>;
}

export interface ApiChat {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  model: string;
  crew_id?: string;
  /** A crew group chat's members (empty or absent for other chats). */
  crew_ids?: string[];
  project_id?: string;
  messages: ApiMessage[];
  /** True while a run is still writing this chat's reply. */
  running?: boolean;
  /** Group chat: crew ids of the members replying right now. */
  replying?: string[];
  /** Group chat: true while answers are being written or waiting their turn. */
  group_busy?: boolean;
  /** With `running`: the live stream position the saved reply is up to date with (-1: before the first event). */
  live_after?: number;
  /** Index of the first message sent (asked for with `from`); older ones were left out. */
  from?: number;
}

export interface ApiChatSummary {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  message_count: number;
  model: string;
  project_id?: string;
  crew_id?: string;
  crew_ids?: string[];
  /** Group chats: who wrote the latest message (a crew id, or empty when you did) and a snippet of it. */
  last_speaker?: string;
  last_preview?: string;
  /** Short plaintext snippet of the most recent message — powers content
   *  matching in SearchModal. Empty string when unavailable. */
  preview?: string;
  /** `"chat"` (interactive, default) or `"automation"` (scheduled-task run).
   *  Filter `automation` out of the main chat list — they surface inside the
   *  scheduled task's run history instead. */
  kind?: string;
}

export interface Integration {
  id: string;
  name: string;
  detected: boolean;
  can_reuse_credentials: boolean;
  detail: string;
  path: string;
}

export interface ComposioStatus {
  enabled: boolean;
  configured: boolean;
  available: boolean;
  connected_apps: string[];
  tool_count: number;
  user_id: string;
}

export interface ComposioAccount {
  app: string;
  status: string;
  account_id: string;
  app_name: string;
  icon: string;
  color: string;
}

export interface ComposioApp {
  id: string;
  name: string;
  icon: string | null;
  color: string;
}

/** One app from Composio's Toolkit Catalog, as the Connectors storefront shows it. */
export interface ComposioToolkit {
  slug: string;
  name: string;
  description: string;
  logo: string;
  categories: string[];
  auth: string[];
  tools: number;
}

export interface CrewMember {
  id: string;
  name: string;
  avatar: string;
  color: string;
  instructions: string;
  apps: string[];
  created_at: number;
  updated_at: number;
}

export type CrewMemberInput = Partial<Pick<CrewMember, "name" | "avatar" | "color" | "instructions" | "apps">>;

export interface CredentialStatus {
  configured: boolean;
  source: "byok" | "claude_code" | "env" | null;
  base_url: string | null;
  shape: string;
  api?: string;
}

/** Another AI app on this computer that can answer chats (OpenCode). */
export interface OtherApp {
  id: string;
  name: string;
  installed: boolean;
  on: boolean;
  /** Empty: the model the app itself is set to. */
  model: string;
}

export interface OtherAppModel {
  id: string;
  name: string;
  /** The company or account it comes from, as the app calls it. */
  from: string;
}

export interface ChatGptPlanStatus {
  /** False while the feature is switched off; nothing else is sent then. */
  available: boolean;
  state?: "signed_out" | "signing_in" | "plan_off" | "connected";
  email?: string;
  error?: string | null;
  models?: number;
}

export interface ModelEntry {
  id: string;
  name: string;
  subtitle: string;
  shape: string;
  credential: string;
  model_id: string;
  base_url_override?: string;
  configured: boolean;
  synthesized: boolean;
}

export interface ProvidersResponse {
  credentials: Record<string, CredentialStatus>;
  models: ModelEntry[];
  default_model: string;
}

export type McpServerState = "connected" | "connecting" | "error" | "idle" | "disabled";

/** State of the managed runtime (`/api/runtime`). */
export type RuntimeStatus =
  | { state: "missing" }
  | { state: "installing"; step: string }
  | { state: "ready"; python: string; node: string }
  | { state: "failed"; error: string }
  | { state: "unsupported" };

/** An MCP connector as served by `/api/mcp/servers`. */
export interface McpServer {
  name: string;
  transport: "stdio" | "http" | "sse";
  /** Command line or URL. */
  target: string;
  enabled: boolean;
  state: McpServerState;
  error: string | null;
  server_name: string | null;
  server_version: string | null;
  tools: { name: string; description: string; read_only: boolean }[];
  config: Record<string, unknown>;
}

/** Servers configured in another app (Claude, Cursor, VS Code, …). */
export interface McpDiscoverySource {
  id: string;
  label: string;
  servers: { name: string; transport: string; target: string; already_added: boolean }[];
}

export interface McpAddResult {
  success?: boolean;
  error?: string;
  results?: { name: string; ok: boolean; error: string | null }[];
}

/** A models.dev provider as served by `/api/providers/catalog`. */
export interface CatalogProvider {
  id: string;
  name: string;
  supported: boolean;
  api: string | null;
  base_url: string;
  /** Env vars that hold the secret key, e.g. ["OPENAI_API_KEY"]. */
  env: string[];
  /** Non-secret URL placeholders, e.g. ["AZURE_RESOURCE_NAME"]. */
  vars: string[];
  doc: string;
  keyless: boolean;
  model_count: number;
  configured: boolean;
}

export interface CatalogModel {
  id: string;
  name: string;
  reasoning: boolean;
  images: boolean;
  context: number;
  output: number;
  cost: { input: number; output: number; cache_read: number; cache_write: number };
  api: string;
  base_url: string;
}

export interface CustomModel {
  id: string;
  name: string;
  shape: string;
  credential: string;
  model_id: string;
  base_url_override: string;
}

/** What the user wrote about themselves in Settings > Profile. It goes into the agent's prompt. */
export interface SettingsProfile {
  name: string;
  work: string;
  about: string;
  reply_style: string;
}

export interface SettingsPublic {
  default_model: string;
  use_claude_code_config: boolean;
  telemetry_enabled: boolean;
  error_reports_enabled?: boolean;
  /** Save short notes of what worked in chats that went well, and reuse them on similar requests. */
  learn_from_runs?: boolean;
  /** Swap keys, card numbers and ID numbers for placeholders before a request leaves the computer. On by default. */
  privacy_mask?: boolean;
  api_keys: Record<string, string>;
  provider_config: Record<string, Record<string, string>>;
  custom_models: CustomModel[];
  /** Models to try, in order, when the chosen one is out of credit or busy. At most 5. */
  backup_models?: string[];
  profile?: SettingsProfile;
  /** The name zWork uses for the user: the profile name, else the onboarding name, else the computer's. */
  display_name?: string;
  /** False while the person has turned memory off (Settings > Memory). */
  memory_enabled?: boolean;
  /** Settings → Usage: monthly spending limit in US dollars, 0 = off. */
  monthly_limit_usd?: number;
}

/** Settings → Usage: this month so far, from what each reply recorded. */
export interface UsageMonth {
  /** `YYYY-MM`, local time. */
  month: string;
  /** Billed to the user's own keys, US dollars. */
  spent: number;
  /** What replies a plan paid for would have cost. */
  plan_covered: number;
  /** Replies whose model has no known price. */
  unpriced: number;
  days: { day: string; spent: number }[];
  /** Chats and scheduled tasks (`kind: "automation"`) with replies this month, most spent first, then most replies. */
  top_chats: { id: string; title: string; kind: string; spent: number; replies: number }[];
  /** Replies per model this month, most first. `cost` is the list price, `spent` the part billed to the user's keys. */
  by_model: { model: string; replies: number; cost: number; spent: number }[];
  /** 0 = no limit. */
  limit: number;
}

/** A shared group chat: a local chat linked to a room other zWork users are in. */
export interface RoomLink {
  chat_id: string;
  room_id: string;
  /** Your user id in the room. */
  me: string;
  /** The room as the cloud has it; null while offline. */
  room: { id: string; title: string; members: { user_id: string; name: string; is_owner: boolean }[] } | null;
}

/** Calls a rooms route; a refusal comes back as `{ error }` in plain words, never a throw. */
async function roomCall<T>(path: string, body?: unknown): Promise<T & { error?: string }> {
  try {
    const r = await localFetch(`/api/rooms${path}`, body === undefined ? undefined : {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) return { ...v, error: v.error || "zWork couldn't do that. Try again." };
    return v;
  } catch {
    return { error: "Couldn't reach zWork. Check that it's running, then try again." } as T & { error?: string };
  }
}

async function j<T>(r: Response): Promise<T> {
  if (!r.ok) {
    const text = await r.text();
    throw new Error(`${r.status} ${r.statusText}: ${text}`);
  }
  return (await r.json()) as T;
}

function sleep(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

/**
 * Map a model id the router echoes (a tier alias, or an upstream id from an
 * older router) to the user-facing tier id, so upstream providers are never
 * shown. Sol is Apex; every other id is the auto router.
 */
export function whitelabelModelName(upstreamId: string | null | undefined): string | undefined {
  if (!upstreamId) return undefined;
  const id = upstreamId.toLowerCase();
  if (id === "zwork-apex" || /gpt-[\d.]+-sol/.test(id)) return "zwork-apex";
  if (id.startsWith("zwork-") || /gemini|luna|glm|deepseek|mimo/.test(id)) return "zwork-auto";
  return undefined;
}

/** True when a backend is running after the command; false if it isn't, it failed, or there's no Tauri. */
async function invokeBackendCommand(command: "ensure_backend" | "restart_backend", args?: { force: boolean }) {
  if (!IS_TAURI) return false;
  try {
    return (await invoke<boolean>(command, args)) === true;
  } catch {
    // The HTTP health check below is authoritative; ignore invoke failures in
    // browser/dev contexts where the command may not exist yet.
    return false;
  }
}

async function healthFetch() {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 5_000);
  const token = await getSidecarToken();
  return fetch(u("/api/health"), {
    signal: controller.signal,
    headers: token ? { "x-zwork-token": token } : undefined,
  })
    .then((r) => j<{ ok: boolean; version: string }>(r))
    .finally(() => clearTimeout(timeout));
}

async function waitForBackendReady(attempts = 60) {
  let lastError: unknown = null;
  for (let i = 0; i < attempts; i += 1) {
    try {
      // Ask the shell to (re)start the backend only after a failed check:
      // this runs before nearly every request, and a healthy backend needs
      // nothing from the shell.
      if (i === 1 || (i > 0 && i % 15 === 0)) await invokeBackendCommand("ensure_backend");
      return await healthFetch();
    } catch (err) {
      lastError = err;
      await sleep(i < 10 ? 500 : 1500);
    }
  }
  throw lastError instanceof Error
    ? lastError
    : new Error("Backend did not become ready.");
}

async function localFetch(path: string, init?: RequestInit) {
  if (IS_TAURI) {
    await waitForBackendReady(6);
  }
  const token = await getSidecarToken();
  if (token) {
    const headers = new Headers(init?.headers);
    headers.set("x-zwork-token", token);
    init = { ...init, headers };
  }
  return fetch(u(path), { ...WEB_CREDENTIALS, ...init });
}

/** What someone tells the zWork team, and where in the app they were. */
export interface ProblemReport {
  note: string;
  email?: string;
  where: "help" | "sign-in" | "crash" | "offline";
}

/** The words alone, straight to the zWork server: for when the engine, which adds the logs, is what's broken. */
async function sendProblemDirectly(problem: ProblemReport): Promise<string> {
  const os = /win/i.test(navigator.platform) ? "windows" : /mac/i.test(navigator.platform) ? "macos" : "linux";
  const r = await fetch("https://api.tryzwork.app/api/logs/report", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ app_version: APP_VERSION, os, files: [{ name: "problem.json", text: JSON.stringify(problem) }] }),
  }).catch(() => null);
  if (!r) throw new Error("Couldn't reach zWork. Check your internet connection and try again.");
  const { code } = await r.json().catch(() => ({}));
  if (!r.ok || !code) throw new Error("zWork couldn't take it right now. Try again later.");
  return code;
}

export interface MeResponse {
  name: string;
  os: string;
  cwd: string;
}

// --- Scheduled Tasks & Inbox ---

/** A recurring task the agent runs on a schedule. See sidecar `schedulestore.rs`. */
export interface ScheduledTask {
  id: string;
  title: string;
  /** The objective sent to the agent on each run. */
  prompt: string;
  /**
   * "time" runs on the clock; "email" runs when matching mail arrives (while
   * zWork is open, at most 4 runs an hour; mail held back past 24h is dropped).
   * An email run only reads and reports; anything else waits in the inbox.
   */
  trigger_type: "time" | "email";
  /** Email jobs: a sender address or domain. From can be faked, so a match is not proof of the sender. */
  email_from?: string | null;
  /** Email jobs: words the subject must contain. */
  email_subject_contains?: string | null;
  interval_minutes: number | null;
  daily_time: string | null; // "HH:MM"
  daily_weekdays: number[] | null; // 0=Sun..6=Sat
  enabled: boolean;
  notify_channel: string; // "inbox"
  model: string | null; // null = default model
  crew_id?: string;
  /** Post to the Inbox only when the result changed since the last run. */
  only_when_changed?: boolean;
  /** App actions it may do without asking, once per run ("Gmail: send email to sam@acme.com"). */
  allowed?: { id: string; label: string }[];
  created_at: number;
  updated_at: number;
  last_run_at: number | null;
  next_run_at: number | null;
  /** The most recent run's automation chat id (deep-link target). */
  last_chat_id: string | null;
  /** A run is in progress right now. */
  running?: boolean;
}

/** A message the agent pushes to the user unprompted. */
export interface InboxItem {
  id: string;
  task_id: string | null;
  chat_id: string | null;
  kind: "summary" | "flag" | "question" | "error" | "approval" | "finance";
  title: string;
  body: string;
  created_at: number;
  read: boolean;
  /** Present while an action waits for the user's OK. */
  pending_action?: { tool: string; params: unknown };
  /** What its job could do without asking from now on, if the user says so. */
  standing_offer?: string;
  /** Finished files this item is about. */
  files?: string[];
  /** When it was acted on or marked done; it then shows under Done. */
  done_at?: number;
}

// --- Mail cache, Today and Notes ---

export interface MailStatus {
  /** Mail can work here: zWork's own Google sign-in, or Gmail through Connected apps (zWork Cloud). */
  configured: boolean;
  /** zWork's own Google sign-in is available; otherwise Mail follows Gmail in Connected apps. */
  sign_in: boolean;
  /** Where the cached mail comes from. */
  source: "google" | "connection" | null;
  connected: boolean;
  email: string | null;
  paused: boolean;
  needs_reauth: boolean;
  connect: { state: "idle" | "waiting" | "done" | "failed"; email?: string; error?: string };
  messages: number;
  retention_days: number;
  sync: { running: boolean; last_sync_at: number | null; last_error: string | null; last_fetched: number };
}

export interface MailSummary {
  id: string;
  thread_id: string;
  from_name: string;
  from_addr: string;
  to: string[];
  subject: string;
  snippet: string;
  date_ms: number;
  unread: boolean;
  labels: string[];
  thread_count: number;
}

export interface MailMessage {
  id: string;
  thread_id: string;
  from_name: string;
  from_addr: string;
  to: string[];
  cc: string[];
  subject: string;
  snippet: string;
  body: string;
  date_ms: number;
  labels: string[];
}

export interface MeetingRef {
  id: string;
  title: string;
  start: string;
  attendees: string[];
}

export interface NoteSummary {
  id: string;
  title: string;
  excerpt: string;
  created_at: number;
  updated_at: number;
  meeting: MeetingRef | null;
}

export interface Note {
  id: string;
  title: string;
  body: string;
  created_at: number;
  updated_at: number;
  meeting: MeetingRef | null;
  tags: string[];
}

/** A recording that is stopped but not yet a note: being transcribed, written up, or failed. */
export interface PendingMeeting {
  id: string;
  started_at: number;
  /** null: interrupted (zWork closed while it was being processed) */
  stage: "downloading" | "transcribing" | "writing" | "failed" | null;
  progress: number | null;
  error: string | null;
}

export interface SpeechModel {
  ready: boolean;
  bytes: number;
  download: { active: boolean; done: number; total: number; error: string | null };
}

export interface MeetingsStatus {
  recording: { id: string; started_at: number; system_audio: boolean } | null;
  pending: PendingMeeting[];
  model: SpeechModel;
}

export interface TodayMeeting {
  id: string;
  title: string;
  start: string;
  end: string;
  all_day: boolean;
  location: string;
  link: string | null;
  attendees: { email: string; name: string }[];
  source: "google" | "zwork";
  related_mail: MailSummary[];
  past_notes: NoteSummary[];
  note_id: string | null;
  note_ref: MeetingRef;
  /** The meeting recorded during this event, if there is one. */
  recording_id: string | null;
}

export interface TodayWaiting {
  thread_id: string;
  message_id: string;
  subject: string;
  from_name: string;
  from_addr: string;
  date_ms: number;
  snippet: string;
  unread: boolean;
  reason: string;
  draft: { item_id: string; body: string } | null;
}

export interface OvernightRun {
  task_id: string;
  title: string;
  ran_at: number;
  status: "done" | "failed" | "needs_you";
  headline: string | null;
  summary: string | null;
  item_ids: string[];
  chat_id: string | null;
  sources: { label: string; url: string | null }[];
}

export interface TodayResponse {
  now_ms: number;
  name: string;
  meetings: TodayMeeting[];
  /** Google meetings from a week back to two weeks ahead, for the week calendar. */
  week_meetings?: TodayMeeting[];
  calendar: { state: "connected" | "not_connected" | "error"; error: string | null };
  waiting: TodayWaiting[];
  /** The Gmail app connection that sends approved replies is connected. */
  can_send: boolean;
  overnight: { label: string; since_ms: number; runs: OvernightRun[] };
  mail: MailStatus;
  auto_draft: boolean;
  inbox_unread: number;
}

export interface SkillMeta {
  slug: string;
  name: string;
  description: string;
  path: string;
  /** Where the loader found it: "user" (your zWork skills folder), "bundled", "project", or another app ("claude", "codex", "agents", ...). */
  source?: string;
  /** Set when the Skills store added it: the skills.sh id it came from. */
  store_id?: string | null;
  /** zWork saved it from a chat ("Save as a skill"). */
  saved?: boolean;
}

/** Skills from one plugin that are added together. */
export interface StorePack {
  title: string;
  /** owner/repo/plugin on GitHub. */
  source: string;
  url: string;
  skills: { id: string; name: string }[];
}

/** A skill on skills.sh, as the store lists it. */
export interface StoreSkill {
  id: string;
  name: string;
  /** owner/repo on GitHub. */
  source: string;
  title?: string;
  description?: string;
  installs?: number;
}

export interface StoreSkillDetail {
  id: string;
  name: string;
  description: string;
  license: string | null;
  source: string;
  url: string;
  instructions: string;
  truncated: boolean;
  files: string[];
  scripts: number;
  /** What a quick scan of the scripts spotted: online, secrets, ai_settings, startup. */
  flags: string[];
  /** The scan hit its size caps and only read part of the scripts. */
  scan_partial: boolean;
  /** update: skills.sh now has a different version than the one added. */
  installed: { source: string; from_store: boolean; update?: boolean } | null;
}

export interface OnboardingStatus {
  completed: boolean;
  skipped?: boolean;
  zwork_md_path?: string;
  zwork_md_exists?: boolean;
}

/**
 * Desktop-control permissions, as macOS records them for zWork Desktop
 * Control (the helper inside zWork.app). Reading this never prompts.
 * `driver_ok` is false when this copy of zWork has no helper.
 */
/** zWork told an old Chrome extension to update itself and is waiting
 *  ("updating"); it can't update itself and needs one reload by hand
 *  ("manual"); or Chrome loads it from another folder ("other_copy"). */
export type ExtensionUpdate = "updating" | "manual" | "other_copy";

export interface DesktopStatus {
  driver_ok: boolean;
  accessibility: boolean;
  screen_recording: boolean;
  source?: string;
  error?: string;
  /** A standalone CuaDriver.app from an earlier zWork is still installed. */
  old_driver?: boolean;
}

export interface OnboardingAnswer {
  key: string;
  question: string;
  answer: string;
}

export interface OnboardingCredential {
  shape: "anthropic" | "openai";
  credential: "anthropic" | "openai" | "claude_code" | "zwork_router";
  api_key: string;
  base_url: string;
  model_id: string;
  model_name: string;
}

export interface OnboardingPayload {
  answers: OnboardingAnswer[];
  credential?: OnboardingCredential;
  prefer_theme?: "light" | "dark" | "system";
  telemetry_enabled?: boolean;
}

export interface Project {
  id: string;
  name: string;
  description: string;
  created_at: number;
  updated_at: number;
  chat_ids: string[];
  starred?: boolean;
  icon?: string;
  /** The folder on the computer this project works in. */
  folder?: string;
  /** True when that folder can't be found (moved, renamed or on a drive that's not plugged in). */
  folder_missing?: boolean;
}

export interface UploadedFile {
  client_id?: string | null;
  name: string;
  path: string;
  mime: string;
  kind: string;
  size: number;
}

export interface HomeWidget {
  id: string;
  title: string;
  updated_at: number;
  /** A widget spec Home draws itself; without one, the widget is a framed page. */
  ui?: string | null;
}

export interface FinanceQuote {
  symbol: string;
  name: string;
  currency?: string;
  price: number | null;
  previousClose: number | null;
  change: number | null;
  changePct: number | null;
  dayHigh?: number | null;
  dayLow?: number | null;
  yearHigh?: number | null;
  yearLow?: number | null;
  volume?: number | null;
  exchange?: string;
  type?: string;
  marketTime?: number | null;
  points?: number[];
}
export interface FinanceCandle { t: number; o: number; h: number; l: number; c: number; v: number }
export interface FinanceChart extends Omit<FinanceQuote, "points"> {
  range: string;
  points: FinanceCandle[];
}
export interface FinanceProfile {
  symbol: string; name: string; sector: string; industry: string; region: string; website: string; description: string;
  exchange: string; marketCap: number | null; volume: number | null; yearRange: string;
  dividend: number | null; yield: number | null; exDividend: string;
  analysts: { rating: string | null; target: number | null; low: number | null; high: number | null; buy: number | null; hold: number | null; sell: number | null };
}
export interface FinanceEarnings {
  symbol: string;
  quarters: { quarter: string; date: string; eps: number | null; estimate: number | null; surprisePct: number | null }[];
  next: string | null;
  release: { date: string; url: string } | null;
}
export interface FinanceOwnership {
  symbol: string;
  insiders: { name: string; role: string; date: string; type: string; shares: number | null; price: number | null; held: number | null }[];
  holders: { name: string; date: string; shares: number | null; change: number | null; changePct: number | null; value: number | null }[];
  institutionalPct: number | null;
}
export interface FinanceCalendar {
  earnings: { date: string; symbol: string; name: string; time: string; estimate: number | null; eps: number | null; surprisePct: number | null; marketCap: number | null }[];
  economy: { date: string; time: string; event: string; actual: string; consensus: string; previous: string }[];
}
export interface FinanceStock {
  symbol: string; name: string; sector: string; industry: string;
  price: number | null; changePct: number | null; marketCap: number | null; pe: number | null;
  revenueGrowth: number | null; netMargin: number | null; dividendYield: number | null; change1m: number | null; changeYtd: number | null;
}
export interface FinanceUniverse { asOf: number; complete: boolean; rows: FinanceStock[] }
export interface FinanceStatementRow { label: string; kind: "usd" | "eps" | "pct" | "shares"; values: (number | null)[] }
export interface FinanceStatements { symbol: string; name: string; period: "annual" | "quarterly"; periods: string[]; sections: { title: string; rows: FinanceStatementRow[] }[] }
export interface FinanceHolding { symbol: string; shares: number; cost: number | null }
export interface FinanceOrder {
  id: string; symbol: string; side: "buy" | "sell"; type: "market" | "limit"; shares: number; limit: number | null;
  status: "filled" | "open" | "cancelled" | "rejected"; created: number; filledAt: number | null; price: number | null; note?: string;
}
export interface FinancePractice { cash: number; start: number; positions: FinanceHolding[]; orders: FinanceOrder[] }
export interface FinanceAlert { id: string; symbol: string; above: number | null; below: number | null; created: number; triggered: number | null; price: number | null }
export interface FinanceSearchHit { symbol: string; name: string; exchange: string; type: string }
export interface FinanceNewsItem { title: string; url: string; source: string; published: number | null }
export interface FinanceYear { year: number; revenue: number | null; operatingIncome: number | null; netIncome: number | null; eps: number | null }
export interface FinanceFiling { form: string; date: string; title: string; url: string; items?: string }
export interface FinanceFinancials { symbol: string; name: string; cik: string; years: FinanceYear[]; filings: FinanceFiling[] }

export const api = {
  /** A line in backend.log from the window (the backend may be the thing that's down, so it goes through the shell). */
  logEvent: (msg: string) => { if (IS_TAURI) invoke("log_event", { msg }).catch(() => {}); },
  health: healthFetch,

  answerQuestion: (chatId: string, answer: string, questionId?: string) =>
    localFetch(`/api/chats/${chatId}/answer-question`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ answer, question_id: questionId }),
    }).then((r) => j<{ status: string }>(r)),

  /** Save a press on an action card under a reply. `busy` means the chat's run is still going. */
  answerCard: (chatId: string, cardId: string, value: string) =>
    localFetch(`/api/chats/${chatId}/cards/${cardId}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ value }),
    }).then((r) => j<{ success: boolean; error?: string }>(r)),

  approveGate: (chatId: string, gateId: string) =>
    localFetch(`/api/chats/${chatId}/gate/${gateId}/approve`, {
      method: "POST",
    }).then((r) => j<{ status: string }>(r)),

  rejectGate: (chatId: string, gateId: string) =>
    localFetch(`/api/chats/${chatId}/gate/${gateId}/reject`, {
      method: "POST",
    }).then((r) => j<{ status: string }>(r)),

  stopChat: (chatId: string) =>
    localFetch(`/api/chats/${chatId}/stop`, {
      method: "POST",
    }).then((r) =>
      j<{ ok?: boolean; success?: boolean; message?: string; steer?: string[]; follow_up?: string[] }>(r),
    ),

  // --- Queue while busy (steer / follow-up / next-run) ---

  /** Steer the live run: the message joins the in-flight context at its
   *  next checkpoint drain. */
  steerChat: (chatId: string, message: string) =>
    localFetch(`/api/chats/${chatId}/steer`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ message }),
    }).then((r) => j<QueueOutcome<string>>(r)),

  /** Queue a follow-up: it drives a next run when the current one finishes. */
  queueFollowUp: (chatId: string, message: string) =>
    localFetch(`/api/chats/${chatId}/follow-up`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ message }),
    }).then((r) => j<QueueOutcome<string>>(r)),

  /** Queue a whole next run after the current one settles. */
  queueNextRun: (chatId: string, message: string) =>
    localFetch(`/api/chats/${chatId}/next-run`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ message }),
    }).then((r) => j<QueueOutcome<string>>(r)),

  /** Snapshot the live run's queued items (kind + text per entry). */
  listChatQueue: (chatId: string) =>
    localFetch(`/api/chats/${chatId}/queue`).then((r) => j<QueueOutcome<QueuedItem[]>>(r)),

  /** Cancel one queued item. "cancelled"/"not_found" mean the text can be
   *  restored to the composer; "consumed" means it already joined the run. */
  cancelChatQueue: (chatId: string, entryId: string) =>
    localFetch(`/api/chats/${chatId}/queue/${entryId}/cancel`, {
      method: "POST",
    }).then((r) => j<QueueOutcome<"cancelled" | "consumed" | "not_found">>(r)),

  /** Set steering / follow-up queue modes ("all" | "one-at-a-time"). */
  setChatQueueMode: (chatId: string, modes: { steering?: "all" | "one-at-a-time"; followUp?: "all" | "one-at-a-time" }) =>
    localFetch(`/api/chats/${chatId}/queue/mode`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ steering: modes.steering, follow_up: modes.followUp }),
    }).then((r) => j<QueueOutcome<null>>(r)),

  truncateMessage: (chatId: string, messageId: string, content: string) => {
    return localFetch(`/api/chats/${chatId}/messages/${messageId}/truncate`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content }),
    }).then((r) => j<{ ok: boolean; chat: any }>(r));
  },

  /** Edit rollback: drop a user message and everything after it. `userIndex`
   *  + `text` locate it when the local id isn't the stored one. */
  rewindMessage: (chatId: string, messageId: string, userIndex: number, text: string) =>
    localFetch(`/api/chats/${chatId}/messages/${messageId}/rewind`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ user_index: userIndex, text }),
    }).then((r) => j<{ success: boolean; error?: string; chat?: any }>(r)),

  forkChat: (chatId: string, atMessageId?: string, before?: boolean) =>
    localFetch(`/api/chats/${chatId}/fork`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ at_message_id: atMessageId, before }),
    }).then((r) => j<{ success: boolean; chat: any; error?: string }>(r)),

  /** Opens a file the agent made in the user's own app, or shows it in the folder. */
  openFile: async (path: string, reveal = false) => {
    const r = await localFetch("/api/files/open", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path, reveal }),
    });
    const body = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(body.error || "Couldn't open the file.");
    return body as { ok: boolean; path: string; revealed: boolean };
  },

  /** Where zWork keeps what it learned from chats that went well, and how many notes are in it. */
  lessonsStatus: () => localFetch("/api/lessons").then((r) => j<{ path: string; count: number }>(r)),

  /** Deletes everything zWork learned from chats. */
  clearLessons: async () => {
    const r = await localFetch("/api/lessons", { method: "DELETE" });
    if (!r.ok) throw new Error("Couldn't delete it. Try again.");
  },

  /** The chats in which every word was said, best first, with a piece of the message around it. */
  searchChats: async (q: string): Promise<{ id: string; excerpt: string }[]> => {
    const r = await localFetch(`/api/chats/search?q=${encodeURIComponent(q)}`);
    return r.ok ? (await r.json()).chats ?? [] : [];
  },

  /** Sends the person's words and the app's error logs (keys and chat text
   *  removed) to the zWork team. Resolves to the report's code. */
  reportProblem: async (problem: ProblemReport) => {
    const r = await localFetch("/api/logs/send", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(problem),
    }).catch(() => null);
    if (!r) return sendProblemDirectly(problem);
    const body = await r.json().catch(() => ({}));
    if (!r.ok || !body.code) throw new Error(body.error || "Couldn't send the report. Try again.");
    return body.code as string;
  },

  /** Tells the zWork team about one harmful or wrong reply. Resolves to its code. */
  reportReply: async (report: { reason: string; note: string; reply: string; model: string }) => {
    const r = await localFetch("/api/replies/report", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(report),
    });
    const body = await r.json().catch(() => ({}));
    if (!r.ok || !body.code) throw new Error(body.error || "Couldn't send the report. Try again.");
    return body.code as string;
  },

  /** Reports a screen crash (a React render error) to the error reports.
   *  The backend drops it when error reports are off in Settings. */
  reportScreenCrash: async (crash: { message: string; component: string }) => {
    await localFetch("/api/errors/render", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(crash),
    });
  },

  /** Opens the folder that holds zWork's log files. */
  openLogFolder: async () => {
    const r = await localFetch("/api/logs/open", { method: "POST" });
    if (!r.ok) {
      const body = await r.json().catch(() => ({}));
      throw new Error(body.error || "Couldn't open the log folder.");
    }
  },

  /** A picture or text file zWork made (in its workspace or working folder), as
   *  a same-origin blob: for the image card's WebGL reveal and the file preview.
   *  The route keeps its old name; it now serves text too. */
  outputFile: async (path: string) => {
    const r = await localFetch("/api/files/output-image", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path }),
    });
    if (!r.ok) throw new Error("That image isn't there anymore. It may have been moved or deleted.");
    return r.blob();
  },

  /** The picture a web page offers for sharing, as a URL for an <img>. Null when it has none, or zWork never saw that page. */
  pagePicture: async (page: string): Promise<string | null> => {
    if (IS_WEB) return null;
    const r = await localFetch(`/api/page-picture?url=${encodeURIComponent(page)}`).catch(() => null);
    return r?.ok ? URL.createObjectURL(await r.blob()) : null;
  },

  /** A web page zWork made, as a URL an iframe can load without the token (see fileopen.rs). */
  htmlPageUrl: async (path: string) => {
    const r = await localFetch("/api/files/page", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path }),
    });
    if (!r.ok) throw new Error("That page isn't there anymore. It may have been moved or deleted.");
    const { id } = (await r.json()) as { id: string };
    // The trailing slash makes the page's folder the base, so ./style.css loads from beside it.
    return u(`/api/files/page/${id}/`);
  },

  statFiles: (paths: string[]) =>
    localFetch("/api/files/stat", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ paths }),
    }).then((r) => j<{ existing: string[] }>(r)),

  listBranches: (chatId: string) =>
    localFetch(`/api/chats/${chatId}/branches`).then((r) =>
      j<{ branches: { id: string; created_at: number; from_message_id: string; message_count: number; preview: string }[] }>(r),
    ),

  restoreBranch: (chatId: string, branchId: string) =>
    localFetch(`/api/chats/${chatId}/branches/${branchId}`, { method: "POST" }).then((r) =>
      j<{ success: boolean; chat: any }>(r),
    ),

  deleteBranch: (chatId: string, branchId: string) =>
    localFetch(`/api/chats/${chatId}/branches/${branchId}`, { method: "DELETE" }).then((r) =>
      j<{ success: boolean; chat: any }>(r),
    ),

  runPythonCode: (code: string) => {
    return localFetch("/api/run-python", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    }).then((r) => j<{ stdout: string; stderr: string }>(r));
  },

  captureScreenshot: () =>
    localFetch("/api/screenshot", {
      method: "POST"
    }).then((r) => j<{ screenshot: string; error?: string }>(r)),

  exportDocx: (title: string, content: string) =>
    localFetch("/api/export/docx", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title, content })
    }).then((r) => r.blob()),

  exportPdf: (title: string, content: string) =>
    localFetch("/api/export/pdf", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title, content })
    }).then((r) => r.blob()),

  getActivityLogs: () =>
    localFetch("/api/activity-logs").then((r) =>
      j<{ logs: Array<{ timestamp: number; filename: string; path: string }> }>(r)
    ),

  waitForBackend: waitForBackendReady,

  // --- Tasks & Calendar ---
  listTasks: () =>
    localFetch("/api/tasks").then((r) => j<{ tasks: any[] }>(r)),

  createTask: (body: { title: string; column?: string; due_date?: string | null; description?: string; assignee?: string; priority?: string }) =>
    localFetch("/api/tasks", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ task: any }>(r)),

  updateTask: (id: string, body: { title: string; column: string; due_date?: string | null; description?: string; assignee?: string; priority?: string }) =>
    localFetch(`/api/tasks/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ task: any }>(r)),

  updateTaskColumn: (id: string, column: string) =>
    localFetch(`/api/tasks/${id}/column`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ column }),
    }).then((r) => j<{ task: any }>(r)),

  deleteTask: (id: string) =>
    localFetch(`/api/tasks/${id}`, {
      method: "DELETE",
    }).then((r) => j<{ ok: boolean }>(r)),

  listEvents: () =>
    localFetch("/api/events").then((r) => j<{ events: any[] }>(r)),

  createEvent: (body: { title: string; date: string; start_time?: string | null; end_time?: string | null }) =>
    localFetch("/api/events", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ event: any }>(r)),

  deleteEvent: (id: string) =>
    localFetch(`/api/events/${id}`, {
      method: "DELETE",
    }).then((r) => j<{ ok: boolean }>(r)),

  // --- Crew ---
  listCrew: () => localFetch("/api/crew").then((r) => j<CrewMember[]>(r)),

  createCrew: (body: CrewMemberInput) =>
    localFetch("/api/crew", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<CrewMember>(r)),

  updateCrew: (id: string, body: CrewMemberInput) =>
    localFetch(`/api/crew/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<CrewMember>(r)),

  deleteCrew: (id: string) =>
    localFetch(`/api/crew/${id}`, { method: "DELETE" }).then(async (r) => {
      if (!r.ok) throw new Error(`${r.status} ${r.statusText}: ${await r.text()}`);
    }),

  // --- Finance (Yahoo prices, SEC filings, Google News, via the sidecar) ---
  financeQuotes: (symbols: string[]) =>
    localFetch(`/api/finance/quotes?symbols=${encodeURIComponent(symbols.join(","))}`).then((r) => j<FinanceQuote[]>(r)),
  financeChart: (symbol: string, range: string) =>
    localFetch(`/api/finance/chart?symbol=${encodeURIComponent(symbol)}&range=${range}`).then((r) => j<FinanceChart>(r)),
  financeSearch: (q: string) =>
    localFetch(`/api/finance/search?q=${encodeURIComponent(q)}`).then((r) => j<FinanceSearchHit[]>(r)),
  financeNews: (q: string, symbol = "") =>
    localFetch(`/api/finance/news?q=${encodeURIComponent(q)}&symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceNewsItem[]>(r)),
  financeProfile: (symbol: string) => localFetch(`/api/finance/profile?symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceProfile>(r)),
  financeEarnings: (symbol: string) => localFetch(`/api/finance/earnings?symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceEarnings>(r)),
  financeOwnership: (symbol: string) => localFetch(`/api/finance/ownership?symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceOwnership>(r)),
  financeCalendar: (days = 5) => localFetch(`/api/finance/calendar?range=${days}`).then((r) => j<FinanceCalendar>(r)),
  financeUniverse: () => localFetch("/api/finance/universe").then((r) => j<FinanceUniverse>(r)),
  financeStatements: (symbol: string, period: "annual" | "quarterly") =>
    localFetch(`/api/finance/statements?symbol=${encodeURIComponent(symbol)}&range=${period}`).then((r) => j<FinanceStatements>(r)),
  financeFilings: (symbol: string) => localFetch(`/api/finance/filings?symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceFiling[]>(r)),
  getPortfolio: () => localFetch("/api/finance/portfolio").then((r) => j<{ holdings: FinanceHolding[] }>(r)),
  setPortfolio: (holdings: FinanceHolding[]) =>
    localFetch("/api/finance/portfolio", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ holdings }) }).then((r) =>
      j<{ holdings: FinanceHolding[] }>(r),
    ),
  getPractice: () => localFetch("/api/finance/practice").then((r) => j<FinancePractice>(r)),
  practiceOrder: (o: { symbol: string; side: "buy" | "sell"; type: "market" | "limit"; shares: number; limit?: number | null }) =>
    localFetch("/api/finance/practice/order", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(o) }).then((r) => j<FinancePractice>(r)),
  practiceCancel: (id: string) =>
    localFetch(`/api/finance/practice/order/${encodeURIComponent(id)}`, { method: "DELETE" }).then((r) => j<FinancePractice>(r)),
  practiceReset: () => localFetch("/api/finance/practice/reset", { method: "POST" }).then((r) => j<FinancePractice>(r)),
  getAlerts: () => localFetch("/api/finance/alerts").then((r) => j<FinanceAlert[]>(r)),
  addAlert: (a: { symbol: string; above?: number | null; below?: number | null }) =>
    localFetch("/api/finance/alerts", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(a) }).then((r) => j<FinanceAlert[]>(r)),
  deleteAlert: (id: string) => localFetch(`/api/finance/alerts/${encodeURIComponent(id)}`, { method: "DELETE" }).then((r) => j<FinanceAlert[]>(r)),
  financeFinancials: (symbol: string) =>
    localFetch(`/api/finance/financials?symbol=${encodeURIComponent(symbol)}`).then((r) => j<FinanceFinancials>(r)),
  getWatchlist: () => localFetch("/api/finance/watchlist").then((r) => j<{ watchlist: string[] }>(r)),
  setWatchlist: (watchlist: string[]) =>
    localFetch("/api/finance/watchlist", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ watchlist }),
    }).then((r) => j<{ watchlist: string[] }>(r)),

  // --- Scheduled Tasks ---
  getLaunchAtLogin: () => (IS_TAURI ? invoke<boolean>("get_launch_at_login") : Promise.resolve(false)),
  setLaunchAtLogin: (enabled: boolean) =>
    IS_TAURI ? invoke("set_launch_at_login", { enabled }) : Promise.resolve(),
  /** Opens the computer's own "choose a folder" window. Null when the user cancels or outside the desktop app. */
  chooseFolder: (startIn?: string) =>
    IS_TAURI ? invoke<string | null>("choose_folder", { startIn: startIn ?? null }) : Promise.resolve(null),
  /**
   * Saves a small text file where the user picks: the computer's own "save"
   * window in the desktop app, a download in the browser. False if cancelled.
   */
  saveTextFile: async (name: string, text: string): Promise<boolean> => {
    if (IS_TAURI) return invoke<boolean>("save_text_file", { name, text });
    const url = URL.createObjectURL(new Blob([text], { type: "text/markdown;charset=utf-8" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    return true;
  },
  listSchedules: () =>
    localFetch("/api/schedules").then((r) => j<{ tasks: ScheduledTask[] }>(r)),

  createSchedule: (body: {
    title: string;
    prompt: string;
    interval_minutes?: number;
    daily_time?: string;
    daily_weekdays?: number[];
    enabled?: boolean;
    model?: string;
    crew_id?: string;
    trigger_type?: "time" | "email";
    email_from?: string;
    email_subject_contains?: string;
    only_when_changed?: boolean;
  }) =>
    localFetch("/api/schedules", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ task: ScheduledTask; error?: string }>(r)),

  updateSchedule: (
    id: string,
    body: {
      title?: string;
      prompt?: string;
      interval_minutes?: number | null;
      daily_time?: string | null;
      daily_weekdays?: number[] | null;
      enabled?: boolean;
      model?: string | null;
      crew_id?: string;
      trigger_type?: "time" | "email";
      email_from?: string | null;
      email_subject_contains?: string | null;
      only_when_changed?: boolean;
    },
  ) =>
    localFetch(`/api/schedules/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ task: ScheduledTask; error?: string }>(r)),

  deleteSchedule: (id: string) =>
    localFetch(`/api/schedules/${id}`, { method: "DELETE" }).then((r) =>
      j<{ success: boolean }>(r),
    ),

  /** Take back what a job may do without asking. */
  stopAllowing: (id: string, rule: string) =>
    localFetch(`/api/schedules/${id}/allowed/${rule}`, { method: "DELETE" }).then((r) => j<{ ok: boolean }>(r)),

  /** Manually trigger a scheduled task run ("Run now"). */
  runScheduleNow: (id: string) =>
    localFetch(`/api/schedules/${id}/run`, { method: "POST" }).then((r) =>
      j<{ success: boolean; error?: string }>(r),
    ),

  // --- Inbox ---
  listInbox: (unreadOnly = false) =>
    localFetch(`/api/inbox${unreadOnly ? "?unread=true" : ""}`).then((r) =>
      j<{ items: InboxItem[]; unread_count: number }>(r),
    ),

  markInboxRead: (id: string) =>
    localFetch(`/api/inbox/${id}`, { method: "PATCH" }).then((r) =>
      j<{ success: boolean }>(r),
    ),

  markAllInboxRead: () =>
    localFetch("/api/inbox/all-read", { method: "POST" }).then((r) =>
      j<{ success: boolean; marked_read: number }>(r),
    ),

  /** `always`: its job may do this on its own from now on. */
  approveInboxItem: (id: string, always = false) =>
    localFetch(`/api/inbox/${id}/approve${always ? "?always=true" : ""}`, { method: "POST" }).then((r) =>
      j<{ ok: boolean; error?: string }>(r),
    ),

  deleteInboxItem: (id: string) =>
    localFetch(`/api/inbox/${id}`, { method: "DELETE" }).then((r) =>
      j<{ success: boolean }>(r),
    ),

  setInboxDone: (ids: string[], done: boolean) =>
    localFetch("/api/inbox/done", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids, done }),
    }).then((r) => j<{ success: boolean; changed: number }>(r)),

  deleteInboxItems: (ids: string[]) =>
    localFetch("/api/inbox/delete", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids }),
    }).then((r) => j<{ success: boolean; removed: number }>(r)),

  // --- Mail cache (on-device Gmail) ---
  mailStatus: () => localFetch("/api/mail/status").then((r) => j<MailStatus>(r)),
  mailConnect: () =>
    localFetch("/api/mail/connect", { method: "POST" }).then((r) => j<{ ok: boolean; url?: string; error?: string }>(r)),
  mailDisconnect: () => localFetch("/api/mail/disconnect", { method: "POST" }).then((r) => j<{ ok: boolean }>(r)),
  mailSync: () => localFetch("/api/mail/sync", { method: "POST" }).then((r) => j<{ ok: boolean; error?: string }>(r)),
  mailClear: () => localFetch("/api/mail/clear", { method: "POST" }).then((r) => j<{ ok: boolean; error?: string }>(r)),
  mailList: (opts: { q?: string; folder?: "inbox" | "unread" | "sent" | "all"; limit?: number; before_ms?: number } = {}) => {
    const p = new URLSearchParams();
    if (opts.q) p.set("q", opts.q);
    if (opts.folder) p.set("folder", opts.folder);
    if (opts.limit) p.set("limit", String(opts.limit));
    if (opts.before_ms) p.set("before_ms", String(opts.before_ms));
    return localFetch(`/api/mail/messages?${p}`).then((r) => j<{ messages: MailSummary[] }>(r));
  },
  mailThread: (threadId: string) =>
    localFetch(`/api/mail/threads/${encodeURIComponent(threadId)}`).then((r) => j<{ messages: MailMessage[]; draft: { item_id: string; body: string } | null; can_send: boolean }>(r)),

  // --- Today ---
  today: (refresh = false) => localFetch(`/api/today${refresh ? "?refresh=1" : ""}`).then((r) => j<TodayResponse>(r)),
  todaySettings: (body: { auto_draft?: boolean }) =>
    localFetch("/api/today/settings", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).then((r) =>
      j<{ ok: boolean; auto_draft: boolean }>(r),
    ),
  todayDraft: (threadId: string) =>
    localFetch(`/api/today/waiting/${encodeURIComponent(threadId)}/draft`, { method: "POST" }).then((r) =>
      j<{ ok: boolean; item?: InboxItem; error?: string }>(r),
    ),
  todayDismiss: (threadId: string) =>
    localFetch(`/api/today/waiting/${encodeURIComponent(threadId)}/dismiss`, { method: "POST" }).then((r) => j<{ ok: boolean }>(r)),
  todayEditDraft: (itemId: string, body: string) =>
    localFetch(`/api/today/drafts/${itemId}`, {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ body }),
    }).then((r) => j<{ ok: boolean; item?: InboxItem; error?: string }>(r)),
  todayPrep: (meeting: MeetingRef) =>
    localFetch("/api/today/prep", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ meeting }) }).then((r) =>
      j<{ ok: boolean; note?: Note; error?: string }>(r),
    ),

  // --- Home widgets ---
  listWidgets: () => localFetch("/api/widgets").then((r) => j<{ widgets: HomeWidget[] }>(r)),
  /** Framed by Home; the page route needs no token (an iframe can't send one). */
  widgetPageUrl: (id: string, version: number, scheme: "light" | "dark") => u(`/api/widgets/${id}/page?v=${version}&scheme=${scheme}`),
  saveWidgetState: (id: string, state: unknown) =>
    localFetch(`/api/widgets/${id}/state`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ state }) }),
  deleteWidget: (id: string) => localFetch(`/api/widgets/${id}`, { method: "DELETE" }),

  // --- Notes ---
  listNotes: (q?: string) =>
    localFetch(`/api/notes${q ? `?q=${encodeURIComponent(q)}` : ""}`).then((r) => j<{ notes: NoteSummary[] }>(r)),
  getNote: (id: string) => localFetch(`/api/notes/${id}`).then((r) => j<{ ok: boolean; note?: Note; error?: string }>(r)),
  createNote: (body: { title?: string; body?: string; meeting?: MeetingRef }) =>
    localFetch("/api/notes", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).then((r) =>
      j<{ ok: boolean; note?: Note; error?: string }>(r),
    ),
  updateNote: (id: string, body: { title?: string; body?: string }) =>
    localFetch(`/api/notes/${id}`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).then((r) =>
      j<{ ok: boolean; note?: Note; error?: string }>(r),
    ),
  deleteNote: (id: string) => localFetch(`/api/notes/${id}`, { method: "DELETE" }).then((r) => j<{ ok: boolean }>(r)),

  // --- Meetings (recorded and transcribed on this computer) ---
  listMeetings: (q?: string) =>
    localFetch(`/api/meetings${q ? `?q=${encodeURIComponent(q)}` : ""}`).then((r) => j<{ meetings: NoteSummary[] }>(r)),
  getMeeting: (id: string) => localFetch(`/api/meetings/${id}`).then((r) => j<{ ok: boolean; meeting?: Note; error?: string }>(r)),
  updateMeeting: (id: string, body: { title?: string; body?: string }) =>
    localFetch(`/api/meetings/${id}`, { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).then((r) =>
      j<{ ok: boolean; meeting?: Note; error?: string }>(r),
    ),
  deleteMeeting: (id: string) => localFetch(`/api/meetings/${id}`, { method: "DELETE" }).then((r) => j<{ ok: boolean }>(r)),
  meetingsStatus: () => localFetch("/api/meetings/status").then((r) => j<MeetingsStatus>(r)),
  /** `event`: the calendar meeting being recorded, when the person pressed its Record button. */
  startMeeting: (event = "") =>
    localFetch(`/api/meetings/start?event=${encodeURIComponent(event)}`, { method: "POST" }).then((r) =>
      j<{ ok: boolean; id?: string; started_at?: number; system_audio?: boolean; error?: string }>(r),
    ),
  /** 16 kHz mono 16-bit little-endian microphone samples. */
  sendMeetingAudio: (id: string, pcm: ArrayBuffer) =>
    localFetch(`/api/meetings/${id}/audio`, { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: pcm }),
  stopMeeting: (id: string) => localFetch(`/api/meetings/${id}/stop`, { method: "POST" }).then((r) => j<{ ok: boolean; error?: string }>(r)),
  downloadMeetingModel: () => localFetch("/api/meetings/model", { method: "POST" }).then((r) => j<{ ok: boolean }>(r)),
  /** The speech model dictation shares with meetings. */
  dictationStatus: () => localFetch("/api/dictation/status").then((r) => j<SpeechModel>(r)),
  /** Fetch the model if it's missing, and load it so the next clip is quick. */
  warmDictation: () => localFetch("/api/dictation/warm", { method: "POST" }).then((r) => j<{ ok: boolean; ready: boolean }>(r)),
  /** 16 kHz mono 16-bit little-endian samples in, text out. */
  transcribeDictation: (pcm: ArrayBuffer, lang: string, words: string) =>
    localFetch(`/api/dictation/transcribe?${new URLSearchParams({ lang, words })}`, {
      method: "POST",
      headers: { "Content-Type": "application/octet-stream" },
      body: pcm,
    }).then((r) => r.json() as Promise<{ ok: boolean; text?: string; error?: string }>),
  retryMeeting: (id: string) => localFetch(`/api/meetings/${id}/process`, { method: "POST" }).then((r) => j<{ ok: boolean; error?: string }>(r)),

  me: () => localFetch("/api/me").then((r) => j<MeResponse>(r)),

  integrations: () =>
    localFetch("/api/integrations").then((r) =>
      j<{ integrations: Integration[] }>(r),
    ),

  composioStatus: () =>
    localFetch("/api/composio/status").then((r) => j<ComposioStatus>(r)),

  composioSetConfig: (body: { enabled?: boolean; api_key?: string }) =>
    localFetch("/api/composio/config", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ ok: boolean; status: ComposioStatus }>(r)),

  composioAccounts: () =>
    localFetch("/api/composio/accounts").then((r) =>
      j<{ accounts: ComposioAccount[] }>(r),
    ),

  composioConnect: (app: string) =>
    localFetch("/api/composio/connect", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ app }),
    }).then((r) => j<{ url: string }>(r)),

  composioDisconnect: (app: string) =>
    localFetch("/api/composio/disconnect", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ app }),
    }).then((r) => j<{ ok: boolean; connected_apps: string[] }>(r)),

  composioApps: () =>
    localFetch("/api/composio/apps").then((r) =>
      j<{ apps: ComposioApp[] }>(r),
    ),

  composioCatalog: () =>
    localFetch("/api/composio/catalog").then((r) =>
      j<{ toolkits: ComposioToolkit[]; source?: "live" | "bundled" }>(r),
    ),

  providers: () =>
    localFetch("/api/providers").then((r) => j<ProvidersResponse>(r)),

  otherApps: () => localFetch("/api/other-apps").then((r) => j<{ apps: OtherApp[] }>(r)),

  setOtherApp: (id: string, patch: { on?: boolean; model?: string }) =>
    localFetch(`/api/other-apps/${id}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(patch),
    }).then((r) => j<{ apps: OtherApp[] }>(r)),

  otherAppModels: (id: string) =>
    localFetch(`/api/other-apps/${id}/models`).then((r) => j<{ models: OtherAppModel[] }>(r)),

  chatGptPlan: () =>
    localFetch("/api/chatgpt").then((r) => j<ChatGptPlanStatus>(r)),

  chatGptSignIn: () =>
    localFetch("/api/chatgpt/sign-in", { method: "POST" }).then((r) => j<{ url: string }>(r)),

  chatGptSignOut: () =>
    localFetch("/api/chatgpt/sign-out", { method: "POST" }).then((r) => j<{ ok: boolean }>(r)),

  usageMonth: () =>
    localFetch("/api/usage/month").then((r) => j<UsageMonth>(r)),

  getSettings: () =>
    localFetch("/api/settings").then((r) => j<SettingsPublic>(r)),

  putSettings: (patch: Partial<{
    api_keys: Record<string, string>;
    provider_config: Record<string, Record<string, string>>;
    default_model: string;
    backup_models: string[];
    use_claude_code_config: boolean;
    telemetry_enabled: boolean;
    error_reports_enabled: boolean;
    learn_from_runs: boolean;
    privacy_mask: boolean;
    memory_enabled: boolean;
    profile: SettingsProfile;
    monthly_limit_usd: number;
  }>) =>
    localFetch("/api/settings", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(patch),
    }).then((r) => j<SettingsPublic>(r)),

  telemetryEvent: (body: {
    event: string;
    session_id?: string;
    properties?: Record<string, unknown>;
    ts?: number;
  }) =>
    localFetch("/api/telemetry/event", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      keepalive: true,
    }).then((r) => j<{ ok: boolean }>(r)),

  providerCatalog: () =>
    localFetch("/api/providers/catalog").then((r) => j<{ providers: CatalogProvider[] }>(r)),

  providerCatalogModels: (id: string) =>
    localFetch(`/api/providers/catalog/${encodeURIComponent(id)}`).then((r) =>
      j<{ id: string; name: string; models: CatalogModel[] }>(r),
    ),

  /** Slash commands: prompt files from zWork/Claude Code/opencode/pi folders, and skills. */
  commands: () =>
    // The web app has no sidecar to read command folders from.
    (IS_WEB ? Promise.resolve(new Response('{"commands":[]}')) : localFetch("/api/commands")).then((r) =>
      j<{ commands: { name: string; description: string; kind: "command" | "skill"; source: string }[] }>(r),
    ),

  /** zWork's managed Python + Node (installed on first launch). */
  runtimeStatus: () => localFetch("/api/runtime").then((r) => j<{ status: RuntimeStatus; dir: string }>(r)),

  runtimeInstall: () =>
    localFetch("/api/runtime", { method: "POST" }).then((r) => j<{ status: RuntimeStatus }>(r)),

  mcpServers: () =>
    localFetch("/api/mcp/servers").then((r) => j<{ servers: McpServer[]; config_path: string }>(r)),

  /** Add one server (`name` + `config`) or a pasted JSON snippet; connects before replying. */
  mcpAdd: (body: { name?: string; config?: Record<string, unknown>; paste?: string }) =>
    localFetch("/api/mcp/servers", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => r.json() as Promise<McpAddResult>),

  mcpRemove: (name: string) =>
    localFetch(`/api/mcp/servers/${encodeURIComponent(name)}`, { method: "DELETE" }).then((r) =>
      j<{ success: boolean }>(r),
    ),

  mcpSetEnabled: (name: string, enabled: boolean) =>
    localFetch(`/api/mcp/servers/${encodeURIComponent(name)}/enabled`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ enabled }),
    }).then((r) => j<{ success: boolean; error?: string | null }>(r)),

  mcpConnect: (name: string) =>
    localFetch(`/api/mcp/servers/${encodeURIComponent(name)}/connect`, { method: "POST" }).then((r) =>
      j<{ success: boolean; error?: string }>(r),
    ),

  mcpDiscover: () => localFetch("/api/mcp/discover").then((r) => j<{ sources: McpDiscoverySource[] }>(r)),

  mcpImport: (source: string, names: string[]) =>
    localFetch("/api/mcp/import", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ source, names }),
    }).then((r) => j<{ success: boolean; imported?: string[]; error?: string }>(r)),

  upsertCustomModel: (body: Omit<CustomModel, "id"> & { id?: string }) =>
    localFetch("/api/custom-models", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ custom_models: CustomModel[]; id: string }>(r)),

  deleteCustomModel: (id: string) =>
    localFetch(`/api/custom-models/${id}`, { method: "DELETE" }).then((r) =>
      j<{ custom_models: CustomModel[] }>(r),
    ),

  listChats: () => {
    const base = IS_WEB ? "/api/web/chats" : "/api/chats";
    return localFetch(base).then((r) => j<{ chats: ApiChatSummary[] }>(r));
  },

  getChat: (id: string, from?: number) => {
    const base = IS_WEB ? `/api/web/chats/${id}` : `/api/chats/${id}`;
    return localFetch(from ? `${base}?from=${from}` : base).then((r) => j<ApiChat>(r));
  },

  deleteChat: (id: string) => {
    const base = IS_WEB ? `/api/web/chats/${id}` : `/api/chats/${id}`;
    return localFetch(base, { method: "DELETE" }).then((r) =>
      j<{ ok: boolean }>(r),
    );
  },

  renameChat: (id: string, title: string) => {
    const base = IS_WEB ? `/api/web/chats/${id}` : `/api/chats/${id}`;
    return localFetch(base, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title }),
    }).then((r) => j<ApiChat>(r));
  },

  /** Moves a chat into a project, or out of one with "". */
  setChatProject: (id: string, projectId: string) =>
    localFetch(`/api/chats/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ project_id: projectId }),
    }).then((r) => j<ApiChat>(r)),

  /** Starts a group chat with 1 to 4 crew members. */
  createGroupChat: (crewIds: string[]) =>
    localFetch("/api/chats", {
      method: "POST",
      headers: { "content-type": "application/json" },
      // A group of people only has no crew names to title it with yet.
      body: JSON.stringify(crewIds.length ? { crew_ids: crewIds } : { title: "Group chat" }),
    }).then((r) => j<ApiChat>(r)),

  /** Sends a message in a group chat: saved at once, answered in turn. */
  groupSend: (id: string, body: { message: string; answer_row?: string; model?: string; effort?: string; plan_mode?: boolean; auto_approve_destructive?: boolean; web_search_enabled?: boolean }) =>
    localFetch(`/api/chats/${id}/group/send`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ message?: ApiMessage; error?: string }>(r)),

  /** Shared group chats on this computer. */
  listRooms: () => roomCall<{ rooms?: RoomLink[] }>(""),
  /** Shares a chat (once) and makes a new invite link. */
  shareChat: (chatId: string) => roomCall<{ link?: string; expires_at?: string }>("/share", { chat_id: chatId }),
  /** Joins with a pasted invite link (or its code); the chat is made here. */
  joinRoom: (code: string) => roomCall<{ chat_id?: string }>("/join", { code }),
  leaveRoom: (chatId: string) => roomCall<{ ok?: boolean }>(`/${chatId}/leave`, {}),
  /** The group's owner takes someone out of a shared chat. */
  removeRoomPerson: (chatId: string, userId: string, name: string) => roomCall<{ ok?: boolean }>(`/${chatId}/remove`, { user_id: userId, name }),
  /** Says something in a shared chat; your crew answers as in any group chat. */
  roomSend: (chatId: string, text: string) => roomCall<{ message?: ApiMessage }>(`/${chatId}/send`, { text }),

  addGroupMember: (id: string, crewId: string) =>
    localFetch(`/api/chats/${id}/members`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ crew_id: crewId }),
    }).then((r) => j<ApiChat & { error?: string }>(r)),

  removeGroupMember: (id: string, crewId: string) =>
    localFetch(`/api/chats/${id}/members/${crewId}`, { method: "DELETE" }).then((r) => j<ApiChat & { error?: string }>(r)),

  setChatCrew: (id: string, crewId: string) =>
    localFetch(`/api/chats/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ crew_id: crewId }),
    }).then((r) => j<ApiChat>(r)),

  /**
   * Persist edits to an individual stored message (content and/or activities).
   * Used to write artifact edits back to disk so they survive restart.
   * No-op in web mode (web chats are ephemeral).
   */
  patchMessage: (
    chatId: string,
    messageId: string,
    patch: { content?: string; activities?: Array<{ id: string; label: string; icon?: string; done: boolean }> },
  ) => {
    if (IS_WEB) return Promise.resolve({ ok: true });
    return localFetch(`/api/chats/${chatId}/messages/${messageId}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(patch),
    }).then((r) => j<{ ok: boolean }>(r));
  },

  // ---- Web chat persistence (Axum API) ----
  webCreateChat: (title: string) =>
    localFetch("/api/web/chats", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title }),
    }).then((r) => j<{ id: string; title: string; created_at: string; updated_at: string }>(r)),

  webAddMessage: (chatId: string, role: string, content: string) =>
    localFetch(`/api/web/chats/${chatId}/messages`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ role, content }),
    }).then((r) => j<{ id: string; chat_id: string; role: string; content: string; created_at: string }>(r)),

  // ---- Desktop control / driver permissions ----
  desktopStatus: () =>
    localFetch("/api/desktop/status").then((r) => j<DesktopStatus>(r)),

  desktopGrant: () =>
    localFetch("/api/desktop/permissions/grant", { method: "POST" }).then((r) =>
      j<DesktopStatus>(r),
    ),

  /** List on-screen windows for the "Share Window" picker. On macOS this
   *  routes through the Tauri host (CoreGraphics FFI) so zWork uses its OWN
   *  Screen Recording grant; Windows and Linux need no grant and go through the
   *  backend's cua-driver. Returns an empty list off Tauri. */
  listWindows: async () => {
    if (!IS_TAURI) return { windows: [] };
    if (!isMacOS()) {
      return localFetch("/api/desktop/windows").then((r) =>
        j<{ windows: Array<{ window_id: number; pid: number; app_name: string; title: string }>; error?: string }>(r),
      );
    }
    try {
      const windows = await invoke<Array<{ window_id: number; pid: number; app_name: string; title: string }>>(
        "list_windows_native",
      );
      return { windows };
    } catch (e) {
      return { windows: [], error: e instanceof Error ? e.message : String(e) };
    }
  },

  /** Whether zWork itself has Screen Recording permission (macOS only). Used by
   *  the Share Window picker to decide whether to prompt for the grant. */
  screenCapturePreflight: () =>
    IS_TAURI
      ? isMacOS()
        ? invoke<boolean>("screen_capture_preflight").catch(() => false)
        : Promise.resolve(true)
      : Promise.resolve(false),

  /** Trigger the native macOS "allow Screen Recording" prompt (prompting). macOS
   *  only honors it on first launch; pair with openScreenRecordingSettings for
   *  re-grants. Returns the post-prompt permission state. */
  requestScreenCapture: () =>
    IS_TAURI
      ? invoke<boolean>("request_screen_capture").catch(() => false)
      : Promise.resolve(false),

  /** Open the macOS Screen Recording privacy pane so the user can grant zWork.
   *  No-op off Tauri / non-macOS. */
  openScreenRecordingSettings: () =>
    IS_TAURI
      ? invoke("open_macos_privacy_pane", { pane: "screen_recording" }).catch(() => {})
      : Promise.resolve(),

  /** Capture a screenshot of a specific window (macOS only, needs Screen
   *  Recording granted to zWork). Returns `{ data_url, mime }` or `{ error }`. */
  captureWindow: async (windowId: number) => {
    if (!IS_TAURI) return { error: "Desktop capture is only available in the app." };
    if (!isMacOS()) {
      return localFetch(`/api/desktop/windows/${windowId}/screenshot`, { method: "POST" }).then((r) =>
        j<{ data_url?: string; mime?: string; error?: string }>(r),
      );
    }
    try {
      const result = await invoke<{ data_url: string; mime?: string }>(
        "capture_window_native",
        // Tauri v2 binds invoke args by the Rust parameter name (snake_case).
        // The Rust command is `fn capture_window_native(window_id: i64)`, so
        // the arg key MUST be `window_id` — `windowId` silently fails to bind.
        { window_id: windowId },
      );
      return { data_url: result.data_url, mime: result.mime || "image/png" };
    } catch (e) {
      return { error: e instanceof Error ? e.message : String(e) };
    }
  },

  browserBridgeStatus: () =>
    localFetch("/api/browser-bridge/status").then((r) =>
      j<{
        connected: boolean;
        version?: string | null;
        outdated?: boolean;
        app_version?: string;
        /** Where updating an out-of-date extension stands (see browser_bridge.rs). */
        update?: ExtensionUpdate | null;
      }>(r),
    ),
  /** A 6-digit code the Chrome extension trades for its key, and the folder Chrome loads it from. */
  extensionPairCode: () =>
    localFetch("/api/extension/pair-code").then((r) =>
      j<{ code: string; expires_in: number; extension_dir: string | null }>(r),
    ),

  /** The up-to-date extension folder zWork keeps for Chrome. */
  extensionFolder: () =>
    localFetch("/api/extension/folder").then((r) => j<{ extension_dir: string | null }>(r)),

  // ---- Skills + onboarding ----
  skills: () =>
    localFetch("/api/skills").then((r) => j<{ skills: SkillMeta[] }>(r)),
  skillStoreShelf: () =>
    localFetch("/api/skills/store/shelf").then((r) =>
      j<{ categories: { key: string; title: string }[]; pack?: StorePack }>(r),
    ),
  /** One category of skills.sh: hand-picked skills with install counts, plus
   *  more from skills.sh. `offline` when skills.sh couldn't be reached. */
  skillStoreBrowse: (category: string) =>
    localFetch(`/api/skills/store/browse?category=${encodeURIComponent(category)}`).then((r) =>
      j<{ key: string; skills: StoreSkill[]; more: StoreSkill[]; offline: boolean }>(r),
    ),
  skillStoreSearch: (q: string) =>
    localFetch(`/api/skills/store/search?q=${encodeURIComponent(q)}`).then((r) => j<{ skills: StoreSkill[] }>(r)),
  skillStoreDetail: (id: string) =>
    localFetch(`/api/skills/store/detail?id=${encodeURIComponent(id)}`).then((r) => j<StoreSkillDetail>(r)),
  skillStoreInstall: (id: string) =>
    localFetch("/api/skills/store/install", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ id }),
    }).then((r) => j<{ ok: boolean; name: string }>(r)),
  skillStoreInstallPack: () =>
    localFetch("/api/skills/store/pack/install", { method: "POST" }).then((r) => j<PackResult>(r)),
  skillStorePackProgress: () =>
    localFetch("/api/skills/store/pack/progress").then((r) =>
      j<{ done: number; total: number; running: boolean; last: PackResult | { error: string } | null }>(r),
    ),
  skillStoreRemove: (name: string) =>
    localFetch("/api/skills/store/remove", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name }),
    }).then((r) => j<{ ok: boolean }>(r)),
  onboardStatus: () =>
    localFetch("/api/onboard/status").then((r) => j<OnboardingStatus>(r)),

  onboardSkip: () =>
    localFetch("/api/onboard/skip", { method: "POST" }).then((r) =>
      j<{ ok: boolean }>(r),
    ),

  onboardComplete: (body: OnboardingPayload) =>
    localFetch("/api/onboard/complete", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) =>
      j<{ ok: boolean; zwork_md_path: string; preview: string }>(r),
    ),

  // ---- Memory (one Markdown file per memory, sidecar `memory/store.rs`) ----
  getMemory: () =>
    localFetch("/api/memory").then((r) => j<{ enabled: boolean; folder: string; entries: MemoryEntry[] }>(r)),

  addMemory: (m: { title: string; body: string; kind?: string }) =>
    localFetch("/api/memory", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(m),
    }).then((r) => j<{ entry: MemoryEntry }>(r)),

  updateMemory: (m: { id: string; title?: string; body?: string; kind?: string }) =>
    localFetch("/api/memory", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(m),
    }).then((r) => j<{ entry: MemoryEntry }>(r)),

  /** Deletes one memory, or every memory when `id` is left out. */
  deleteMemory: (id?: string) =>
    localFetch(id ? `/api/memory?id=${encodeURIComponent(id)}` : "/api/memory", { method: "DELETE" }).then((r) =>
      j<{ ok: boolean }>(r),
    ),

  // ---- User MD (zwork.md) ----
  getUserMd: () =>
    localFetch("/api/user-md").then((r) => j<{ content: string }>(r)),

  putUserMd: (content: string) =>
    localFetch("/api/user-md", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content }),
    }).then((r) => j<{ ok: boolean }>(r)),

  uploadFiles: (files: Array<{
    client_id?: string | null;
    name: string;
    mime: string;
    kind: string;
    text_content?: string | null;
    data_url?: string | null;
  }>) =>
    localFetch("/api/uploads", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ files }),
    }).then((r) => j<{ files: UploadedFile[] }>(r)),

  listUploads: () =>
    localFetch("/api/uploads").then((r) =>
      j<{ files: Array<{ name: string; size: number; mime: string; content: string; path: string }> }>(r)
    ),

  // ---- Projects ----
  listProjects: () =>
    localFetch("/api/projects").then((r) => j<{ projects: Project[] }>(r)),

  createProject: (name: string, description?: string, icon?: string, folder?: string) =>
    localFetch("/api/projects", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        name,
        description: description || "",
        ...(icon ? { icon } : {}),
        ...(folder ? { folder } : {}),
      }),
    }).then((r) => j<{ project?: Project; error?: string }>(r)),

  updateProject: (
    id: string,
    data: { name?: string; description?: string; starred?: boolean; icon?: string; folder?: string },
  ) =>
    localFetch(`/api/projects/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(data),
    }).then((r) => j<{ project?: Project; error?: string }>(r)),

  /** Removes the project. Its chats move to the main list unless deleteChats is set. The folder is never touched. */
  deleteProject: (id: string, opts?: { deleteChats?: boolean }) =>
    localFetch(`/api/projects/${id}${opts?.deleteChats ? "?delete_chats=true" : ""}`, { method: "DELETE" }).then((r) =>
      j<{ ok: boolean }>(r),
    ),

  getProjectContext: (id: string) =>
    localFetch(`/api/projects/${id}/context`).then((r) =>
      j<{ content: string }>(r),
    ),

  ollamaModels: (base_url: string, api_key: string) =>
    localFetch(`/api/ollama/models`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ base_url, api_key }),
    }).then((r) =>
      j<{ models: { id: string; name: string }[]; error?: string }>(r),
    ),

  /**
   * Pull an Ollama model with streaming progress. Calls POST /api/ollama/pull
   * and reads the SSE stream, invoking `onProgress` for each status record
   * (e.g. {status:"downloading", total, completed}, {status:"success"}).
   * Resolves when the stream ends ([DONE]); rejects on connection error.
   */
  ollamaPull: async (
    model: string,
    base_url: string,
    api_key: string,
    onProgress: (rec: OllamaPullProgress) => void,
    signal?: AbortSignal,
  ): Promise<void> => {
    const resp = await localFetch(`/api/ollama/pull`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ model, base_url, api_key }),
      signal,
    });
    if (!resp.ok) {
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || `Pull failed (${resp.status})`);
    }
    if (!resp.body) throw new Error("No response stream");
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buf = "";
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      // SSE events are separated by blank lines; each has `data: <payload>`.
      let idx: number;
      while ((idx = buf.indexOf("\n\n")) !== -1) {
        const block = buf.slice(0, idx);
        buf = buf.slice(idx + 2);
        const dataLine = block
          .split("\n")
          .find((l) => l.startsWith("data:"));
        if (!dataLine) continue;
        const payload = dataLine.slice(5).trim();
        if (payload === "[DONE]") return;
        try {
          const rec = JSON.parse(payload) as OllamaPullProgress;
          onProgress(rec);
          if (rec.status === "success") return;
          if (rec.error) throw new Error(rec.error);
        } catch (e) {
          if (e instanceof Error && e.message) throw e;
          // Non-JSON line — ignore (keepalive etc.)
        }
      }
    }
  },

  putProjectContext: (id: string, content: string) =>
    localFetch(`/api/projects/${id}/context`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content }),
    }).then((r) => j<{ ok: boolean }>(r)),

  getProjectMemory: (id: string) =>
    localFetch(`/api/projects/${id}/memory`).then((r) =>
      j<{ content: string }>(r),
    ),

  putProjectMemory: (id: string, content: string) =>
    localFetch(`/api/projects/${id}/memory`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content }),
    }).then((r) => j<{ ok: boolean }>(r)),

  getProjectTimeline: (id: string) =>
    localFetch(`/api/projects/${id}/timeline`).then((r) =>
      j<{ content: string }>(r),
    ),

  refactor: (body: {
    code: string;
    instruction: string;
    mode?: string;
    model?: string;
  }) =>
    localFetch("/api/refactor", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) =>
      j<{ refactored_code: string; explanation: string; steps: string[] }>(r)
    ),

  scrape: (url: string) =>
    localFetch("/api/scrape", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ url }),
    }).then((r) => j<{ markdown: string; title: string }>(r)),

  getProjectFiles: (projectId: string) =>
    localFetch(`/api/projects/${projectId}/files`).then((r) =>
      j<{
        files: Array<{ name: string; display_name?: string; size: number; path: string }>;
        folder_missing?: boolean;
      }>(r),
    ),

  uploadProjectFiles: (projectId: string, body: { files: Array<{ name: string; mime: string; kind: string; data_url: string }> }) =>
    localFetch(`/api/projects/${projectId}/files`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => j<{ files: Array<{ name: string; path: string }>; failed?: string[] }>(r)),

  deleteProjectFile: (projectId: string, filename: string) =>
    localFetch(`/api/projects/${projectId}/files/${encodeURIComponent(filename)}`, {
      method: "DELETE",
    }).then((r) => j<{ ok: boolean }>(r)),
};

// ------ SSE streaming for chat ------

/** Envelope for the queue-while-busy endpoints: `queued` tells whether a
 *  live run accepted the item (`not-busy` = no run to queue against). */
export interface QueueOutcome<T> {
  queued: boolean;
  result?: T;
  reason?: string;
  error?: string;
}

/** One queued message on the live run, as the backend reports it. */
export interface QueuedItem {
  entry_id: string;
  kind: "steer" | "follow_up" | "next_run" | "write";
  text: string;
}

export type StreamEvent =
  | { type: "chat"; id: string; title: string }
  | { type: "status"; text: string }
  | { type: "delta"; text: string }
  /** The AI service broke off and is asked again: `text`, the half answer, goes away. */
  | { type: "retry"; text: string }
  | { type: "thinking_delta"; text: string }
  | { type: "thinking_end" }
  | { type: "meta"; provider: string; resolved_model: string; upstream_provider?: string }
  /** The chosen model couldn't answer, so a backup did. `text` is ready to show. */
  | { type: "backup_model"; text: string; from: string; to: string }
  /** This month's spend passed 80% of the monthly limit; the run goes ahead. */
  | { type: "spend_warning"; text: string }
  /** This month's spend reached the monthly limit; nothing ran. */
  | { type: "spend_limit"; text: string }
  | { type: "done" }
  | { type: "end" }
  | { type: "heartbeat" }
  | { type: "error"; text: string }
  | { type: "needs_setup" }
  | { type: "activity"; id: string; label: string; icon?: string; done?: boolean; tool_use_id?: string }
  | { type: "tool_use"; id: string; name: string; input?: unknown }
  | { type: "tool_result"; tool: string; ok: boolean; message: string; tool_use_id?: string }
  | { type: "tool_progress"; tool_id: string; label: string }
  | { type: "tool_start"; tool: string; input?: unknown }
  | { type: "tool_complete"; tool: string; ok: boolean; message: string }
  | { type: "usage"; prompt_tokens?: number; completion_tokens?: number; total_tokens?: number }
  | { type: "permission"; tool: string; risk: "safe" | "sensitive" | "destructive"; reason: string; blocked: boolean; gate_id?: string; tool_use_id?: string }
  | { type: "compaction"; status: "complete" | "failed"; before_chars?: number; after_chars?: number; model?: string; error?: string }
  | { type: "subagent_started"; task_id: string; description: string }
  | { type: "subagent_progress"; task_id: string; status: "pending" | "running" | "completed" | "failed" }
  | { type: "subagent_delta"; task_id: string; text: string }
  | { type: "subagent_activity"; task_id: string; event: StreamEvent }
  | { type: "subagent_done"; task_id: string; result?: string; error?: string }
  | { type: "ask_question"; chat_id: string; question_id?: string; question: string; options: string[] }
  | { type: "permission_recovery"; tool_use_id?: string; kind?: string; message: string }
  /** An action card the agent put under its reply (connect an app, open Settings). */
  | { type: "card"; tool_use_id: string; card: unknown }
  | { type: "todo_update"; todos: Array<{ id: string; content: string; status: "pending" | "in_progress" | "completed" }> }
  | { type: "queue"; items: QueuedItem[] }
  | { type: "user_message"; text: string; assistant_id?: string }
  | { type: "queued"; entry_id: string }
  | { type: "message_ids"; user?: string | null; assistant?: string }
  | { type: "run_state"; live: boolean; run_id?: string; cursor?: number; started_at?: number }
  /** Client-side only: an attempt to reach the local engine failed and streamChat is about to retry. */
  | { type: "connection_lost" }
  /** Client-side only: the connection dropped during the reply. This is the saved chat, whole, now that the reply is over. */
  | { type: "caught_up"; chat: ApiChat };

/** The web app's only context: who it is and the current date and time. */
function webSystemPrompt(): string {
  const now = new Date();
  const date = now.toLocaleDateString(undefined, { weekday: "long", year: "numeric", month: "long", day: "numeric" });
  const time = now.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit", timeZoneName: "short" });
  return [
    "You are zWork, a helpful AI work assistant.",
    `Today is ${date}. The user's local time is ${time}.`,
    "This is the zWork web app: you can read text and images the user sends, but you cannot browse, open files or use tools here. If a task needs that, say the zWork desktop app can do it.",
    "Reply in the language the user writes in. Be concise and direct.",
  ].join("\n");
}

/** A router refusal in words a user can act on. */
function routerErrorText(status: number, body: string): string {
  const code = body.trim().replace(/^"+|"+$/g, "");
  switch (code) {
    case "root_request_quota_exceeded":
      return "You've used this period's allowance. It refills over the next few hours; upgrading raises it.";
    case "model_requires_pro_tier":
      return "That model needs the Pro plan.";
    case "model_requires_max_tier":
      return "That model needs the Max plan.";
    case "too_many_active_runs":
      return "Another reply is still running. Wait for it to finish, then try again.";
    case "team_access_required":
      return "Your account doesn't have team access. Pick another model.";
    case "team_disclosure_required":
      return "Pick this team model again and accept its notice to use it.";
    case "team_models_off":
      return "Team models are turned off right now. Pick another model.";
    case "not_signed_in":
    case "gateway_access_denied":
      return "Your session expired. Sign in again.";
    default:
      console.warn("router refused the request", status, code);
      return "The AI service couldn't answer just now. Try again in a moment.";
  }
}

/** Web-mode streaming: a plain chat completion through the router, its SSE
 *  translated into the event format the UI expects. */
async function streamChatWeb(
  body: {
    chat_id?: string;
    run_id?: string;
    message: string;
    model?: string;
    artifact_mode?: boolean;
    project_id?: string;
    plan_mode?: boolean;
    auto_approve_destructive?: boolean;
    attachments?: Array<{
      client_id?: string | null;
      name: string;
      path: string;
      data_url?: string;
      mime: string;
      kind: string;
    }>;
    web_search_enabled?: boolean;
    effort?: string;
    history?: { role: "user" | "assistant"; content: string }[];
  },
  onEvent: (evt: StreamEvent) => void,
  signal?: AbortSignal,
): Promise<void> {
  const cloudToken = typeof window !== "undefined"
    ? window.localStorage.getItem("zwork:cloud-token") || ""
    : "";

  // The web app is a plain chat on the auto router: no tools, so it stays on
  // the cheap model, and no Apex (that needs the desktop app).
  const friendlyModel = "zwork-auto";

  const headers: Record<string, string> = {
    "content-type": "application/json",
    ...clientHeaders(),
    ...(body.run_id ? { "x-zwork-run-id": body.run_id } : {}),
    ...(body.chat_id ? { "x-zwork-chat-id": body.chat_id } : {}),
    ...(body.project_id ? { "x-zwork-project-id": body.project_id } : {}),
  };
  if (cloudToken) headers["authorization"] = `Bearer ${cloudToken}`;

  const images = (body.attachments ?? []).filter((a) => a.mime.startsWith("image/") && a.data_url);
  const userContent = images.length
    ? [
        ...(body.message ? [{ type: "text" as const, text: body.message }] : []),
        ...images.map((a) => ({ type: "image_url" as const, image_url: { url: a.data_url } })),
      ]
    : body.message;

  const upstreamBody = {
    model: friendlyModel,
    messages: [
      { role: "system" as const, content: webSystemPrompt() },
      ...(body.history ?? []),
      { role: "user" as const, content: userContent },
    ],
    stream: true,
    max_tokens: 16384,
    ...(body.effort ? { reasoning: { effort: body.effort } } : {}),
  };

  const webChatTitle = body.message
    ? body.message.slice(0, 56)
    : body.attachments?.some((a) => a.kind === "image")
      ? "Image"
      : "New chat";

  // Create or reuse a server-side web chat for persistence
  let serverChatId = body.chat_id;
  if (!serverChatId || serverChatId.startsWith("tmp_") || serverChatId.startsWith("web_")) {
    try {
      const chat = await fetch(u("/api/web/chats"), {
        ...WEB_CREDENTIALS,
        method: "POST",
        headers,
        body: JSON.stringify({ title: webChatTitle }),
      }).then((r) => r.json() as Promise<{ id: string }>);
      serverChatId = chat.id;
    } catch { /* persistence failure is non-fatal */ }
  }

  // Save user message to server
  if (serverChatId) {
    try {
      await fetch(u(`/api/web/chats/${serverChatId}/messages`), {
        ...WEB_CREDENTIALS,
        method: "POST",
        headers,
        body: JSON.stringify({ role: "user", content: body.message || webChatTitle }),
      });
    } catch { /* non-fatal */ }
  }

  onEvent({ type: "chat", id: serverChatId || `web_${Date.now()}`, title: webChatTitle });
  onEvent({ type: "status", text: "Thinking" });

  const resp = await fetch(u("/api/v1/chat/completions"), {
    ...WEB_CREDENTIALS,
    method: "POST",
    headers,
    body: JSON.stringify(upstreamBody),
    signal,
  });

  if (!resp.ok) {
    const text = await resp.text().catch(() => "");
    onEvent({ type: "error", text: routerErrorText(resp.status, text) });
    onEvent({ type: "end" });
    return;
  }

  // Extract provider/model from response headers. The router may echo the
  // upstream model id in x-zwork-router-model; map it back to the friendly
  // zWork name so the upstream provider is never surfaced to the user.
  const provider = resp.headers.get("x-zwork-router-provider") || "zwork-router";
  const rawRouterModel = resp.headers.get("x-zwork-router-model");
  const displayModel = whitelabelModelName(rawRouterModel) ?? friendlyModel;
  onEvent({ type: "meta", provider, resolved_model: displayModel, upstream_provider: provider });

  onEvent({ type: "status", text: "Drafting" });

  let assistantText = "";

  if (resp.body) {
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buf = "";
    // The router's /api/v1/chat/completions returns OpenAI-shaped SSE
    // ({"choices":[{"delta":{...}}]} + "data: [DONE]"); the Anthropic-shaped
    // /api/v1/messages path returns content_block_delta/message_stop events.
    // Handle BOTH so either endpoint feeds the UI.
    let sawMessageStop = false;
    const handleParsedChunk = (chunk: any) => {
      // Anthropic shape
      if (chunk.type === "content_block_delta" && chunk.delta?.type === "text_delta" && chunk.delta?.text) {
        assistantText += chunk.delta.text;
        onEvent({ type: "delta", text: chunk.delta.text });
      }
      if (chunk.type === "content_block_delta" && chunk.delta?.type === "thinking_delta" && chunk.delta?.thinking) {
        onEvent({ type: "thinking_delta", text: chunk.delta.thinking });
      }
      // OpenAI shape
      if (Array.isArray(chunk.choices) && chunk.choices.length > 0) {
        const delta = chunk.choices[0]?.delta;
        if (delta?.content) {
          assistantText += delta.content;
          onEvent({ type: "delta", text: delta.content });
        }
        // OpenRouter / DeepSeek reasoning fields.
        const reasoning = delta?.reasoning_content ?? delta?.reasoning;
        if (typeof reasoning === "string" && reasoning) {
          onEvent({ type: "thinking_delta", text: reasoning });
        }
      }
      if (chunk.type === "message_stop") {
        sawMessageStop = true;
      }
    };
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      let idx: number;
      while ((idx = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, idx).trim();
        buf = buf.slice(idx + 1);
        if (!line.startsWith("data:")) continue;
        const data = line.slice(5).trim();
        if (!data) continue;
        if (data === "[DONE]") {
          sawMessageStop = true;
          continue;
        }
        try {
          handleParsedChunk(JSON.parse(data));
        } catch { /* ignore malformed */ }
        if (sawMessageStop) break;
      }
    }
  } else {
    const text = await resp.text();
    for (const line of text.split("\n")) {
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (!data || data === "[DONE]") continue;
      try {
        const chunk = JSON.parse(data);
        if (chunk.type === "content_block_delta" && chunk.delta?.type === "text_delta" && chunk.delta?.text) {
          assistantText += chunk.delta.text;
          onEvent({ type: "delta", text: chunk.delta.text });
        }
        if (chunk.type === "content_block_delta" && chunk.delta?.type === "thinking_delta" && chunk.delta?.thinking) {
          onEvent({ type: "thinking_delta", text: chunk.delta.thinking });
        }
        if (Array.isArray(chunk.choices) && chunk.choices.length > 0) {
          const delta = chunk.choices[0]?.delta;
          if (delta?.content) {
            assistantText += delta.content;
            onEvent({ type: "delta", text: delta.content });
          }
          const reasoning = delta?.reasoning_content ?? delta?.reasoning;
          if (typeof reasoning === "string" && reasoning) {
            onEvent({ type: "thinking_delta", text: reasoning });
          }
        }
      } catch { /* ignore */ }
    }
  }

  // Save assistant response to server
  if (serverChatId && assistantText) {
    try {
      await fetch(u(`/api/web/chats/${serverChatId}/messages`), {
        ...WEB_CREDENTIALS,
        method: "POST",
        headers,
        body: JSON.stringify({ role: "assistant", content: assistantText }),
      });
    } catch { /* non-fatal */ }
  }

  onEvent({ type: "done" });
  onEvent({ type: "end" });
}

/**
 * Demo-mode streaming: posts to the public, unauthenticated /api/demo/chat
 * endpoint and translates the Anthropic-shaped SSE into the StreamEvent union
 * the UI expects. Mirrors streamChatWeb's event mapping but:
 *   - sends no Authorization header (anonymous)
 *   - sends only { messages } — the server hardcodes model + system prompt
 *   - performs no /api/web/chats persistence (demo is ephemeral)
 *   - surfaces 429/503 as friendly errors matching the demo's limits
 *
 * `body.attachments` is ignored: the demo endpoint is text-only. Multi-turn
 * context is reconstructed from the store's prior messages by the caller (the
 * `send` action already passes only the new `message`; we rebuild history here
 * from nothing because the demo endpoint receives the full conversation).
 */
async function streamChatDemo(
  body: {
    chat_id?: string;
    run_id?: string;
    message: string;
    model?: string;
    artifact_mode?: boolean;
    project_id?: string;
    plan_mode?: boolean;
    auto_approve_destructive?: boolean;
    attachments?: Array<{
      client_id?: string | null;
      name: string;
      path: string;
      data_url?: string;
      mime: string;
      kind: string;
    }>;
    web_search_enabled?: boolean;
  },
  onEvent: (evt: StreamEvent) => void,
  signal?: AbortSignal,
): Promise<void> {
  // The demo endpoint takes the full conversation as { messages }. We only
  // have the current turn here; prior context is owned by the store. To keep
  // the demo multi-turn, we send just this user message — the server treats
  // each request as a single-turn exchange, which is the expected demo shape.
  // (The store's `send` reconstructs history for the gateway path; for demo
  // we deliberately keep it stateless to match the endpoint's design.)
  const messages = [{ role: "user" as const, content: body.message }];

  const resp = await fetch(u("/api/demo/chat"), {
    method: "POST",
    headers: { "content-type": "application/json", ...clientHeaders() },
    body: JSON.stringify({ messages }),
    signal,
  });

  if (!resp.ok) {
    const text = await resp.text().catch(() => "");
    let friendly: string;
    switch (resp.status) {
      case 429:
        friendly =
          "You've hit the demo's rate limit. Wait a bit and try again, or download the desktop app for unlimited use.";
        break;
      case 503:
        friendly = "The demo isn't available right now. Try again in a moment.";
        break;
      case 404:
        friendly = "The demo isn't available right now. Grab the desktop app at tryzwork.app.";
        break;
      default:
        console.warn("demo request failed", resp.status, text);
        friendly = "The demo couldn't answer just now. Try again in a moment.";
    }
    onEvent({ type: "error", text: friendly });
    onEvent({ type: "end" });
    return;
  }

  // Provider/model from response headers (the demo endpoint sets x-zwork-router-*).
  const provider = resp.headers.get("x-zwork-router-provider") || "zwork-demo";
  const routerModel = whitelabelModelName(resp.headers.get("x-zwork-router-model")) ?? "zwork-auto";
  onEvent({ type: "meta", provider, resolved_model: routerModel, upstream_provider: provider });
  onEvent({ type: "status", text: "Drafting" });

  if (!resp.body) {
    onEvent({ type: "error", text: "No response stream from the demo server." });
    onEvent({ type: "end" });
    return;
  }

  const reader = resp.body.getReader();
  const decoder = new TextDecoder();
  let buf = "";
  let sawText = false;
  // The demo caps output tokens server-side; without this flag a long answer
  // that hits the cap just stops mid-sentence with no indication why.
  let truncatedByLimit = false;

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += decoder.decode(value, { stream: true });
    let idx: number;
    while ((idx = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, idx).trim();
      buf = buf.slice(idx + 1);
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (!data) continue;
      try {
        const chunk = JSON.parse(data);
        // Text answer deltas — same shape streamChatWeb handles.
        if (
          chunk.type === "content_block_delta" &&
          chunk.delta?.type === "text_delta" &&
          chunk.delta?.text
        ) {
          sawText = true;
          onEvent({ type: "delta", text: chunk.delta.text });
        }
        // Reasoning deltas → process panel (not blended into the answer).
        if (
          chunk.type === "content_block_delta" &&
          chunk.delta?.type === "thinking_delta" &&
          chunk.delta?.thinking
        ) {
          onEvent({ type: "thinking_delta", text: chunk.delta.thinking });
        }
        if (
          chunk.type === "message_delta" &&
          chunk.delta?.stop_reason === "max_tokens"
        ) {
          truncatedByLimit = true;
        }
        if (chunk.type === "message_stop") {
          break;
        }
      } catch {
        /* malformed SSE line — ignore */
      }
    }
  }

  if (truncatedByLimit) {
    onEvent({
      type: "error",
      text: "Demo response truncated at the length limit. Sign in or use the desktop app for full-length responses.",
    });
  } else if (!sawText) {
    onEvent({ type: "error", text: "The model returned an empty response. Try rephrasing." });
  }
  onEvent({ type: "done" });
  onEvent({ type: "end" });
}

export async function streamChat(
  body: {
    chat_id?: string;
    run_id?: string;
    message: string;
    model?: string;
    artifact_mode?: boolean;
    project_id?: string;
    crew_id?: string;
    plan_mode?: boolean;
    auto_approve_destructive?: boolean;
    attachments?: Array<{
      client_id?: string | null;
      name: string;
      path: string;
      data_url?: string;
      mime: string;
      kind: string;
    }>;
    web_search_enabled?: boolean;
    effort?: string;
    history?: { role: "user" | "assistant"; content: string }[];
    /** Watch the chat's run that is already going (after a reload) instead of sending a message. */
    resume?: boolean;
    /** With `resume`: follow the run after this stream position (the saved text ends there), not from now. */
    resume_after?: number;
    /** What the user has open next to the chat, e.g. the Finance tab's stock. */
    screen_context?: string;
    /** The press on an action card this message follows (a finished connect). */
    card_answer?: { card_id: string; value: string };
  },
  onEvent: (evt: StreamEvent) => void,
  signal?: AbortSignal,
): Promise<void> {
  // Public no-login demo: route to the unauthenticated /api/demo/chat
  // endpoint instead of the gateway. Must come before the IS_WEB branch,
  // which targets the authenticated /api/v1/messages path.
  if (isDemoMode()) {
    return streamChatDemo(body, onEvent, signal);
  }
  if (IS_WEB) {
    return streamChatWeb(body, onEvent, signal);
  }

  let sawEvent = false;
  let sawTerminal = false;
  let sawServerError = false;
  let attemptedRecovery = false;
  let retryCount = 0;
  // Re-attach bookkeeping: the real chat id (server-assigned ids arrive on
  // the `chat` event; tmp_ placeholders never have a live run) and the last
  // bus seq seen — together they let a dropped stream resume the SAME run
  // via GET /api/chats/:id/run/live?after=<seq> instead of re-POSTing the
  // message (which would start a duplicate run and re-bill it).
  let liveChatId =
    body.chat_id && !body.chat_id.startsWith("tmp_") ? body.chat_id : undefined;
  let lastSeq: number | undefined;
  let runGone = false;
  // The connection broke at least once during this reply.
  let dropped = false;
  const noteEvent = (evt: any) => {
    sawEvent = true;
    if (evt.type === "chat" && typeof evt.id === "string" && !evt.id.startsWith("tmp_")) {
      liveChatId = evt.id;
    }
    if (evt.type === "done" || evt.type === "end") {
      sawTerminal = true;
    }
    if (evt.type === "error") {
      sawServerError = true;
    }
    if (typeof evt.seq === "number") {
      lastSeq = evt.seq;
    }
  };
  const parseFrame = (frame: string) => {
    for (const line of frame.split("\n")) {
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (!data) continue;
      try {
        const evt = JSON.parse(data) as StreamEvent;
        noteEvent(evt);
        // After a break, `settled` says it's over, once the reply is whole on screen.
        if (sawTerminal && dropped) return;
        onEvent(evt);
      } catch {
        /* ignore malformed partial event */
      }
    }
  };

  const readStream = async () => {
    const sidecarToken = await getSidecarToken();
    const resp = await fetch(u("/api/chat/stream"), {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...clientHeaders(),
        ...(sidecarToken ? { "x-zwork-token": sidecarToken } : {}),
        ...(body.run_id ? { "x-zwork-run-id": body.run_id } : {}),
        ...(body.chat_id ? { "x-zwork-chat-id": body.chat_id } : {}),
        ...(body.project_id ? { "x-zwork-project-id": body.project_id } : {}),
      },
      body: JSON.stringify(body),
      signal,
    });
    if (!resp.ok || !resp.body) {
      const text = await resp.text().catch(() => "");
      console.warn("chat stream refused", resp.status, text);
      onEvent({ type: "error", text: "zWork couldn't start this reply. Try again in a moment." });
      return;
    }
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buf = "";
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      let idx: number;
      // SSE frames are separated by blank lines
      while ((idx = buf.indexOf("\n\n")) >= 0) {
        const frame = buf.slice(0, idx);
        buf = buf.slice(idx + 2);
        parseFrame(frame);
      }
    }
    if (buf.trim()) {
      parseFrame(buf);
    }
    if (!sawTerminal && !sawServerError) {
      throw new Error("Stream closed before terminal event.");
    }
  };

  // Re-attach to the live run's event bus after a connection drop: the
  // durable run keeps going server-side, so instead of re-POSTing the
  // message (a duplicate run, billed twice) we resume the SAME run's event
  // stream from the last bus seq we saw. Returns true when the engine answered
  // (even if that attachment also dropped, or the run is over: `runGone`);
  // false when it couldn't be reached.
  const attachLive = async (): Promise<boolean> => {
    runGone = false;
    if (!liveChatId) return false;
    const sidecarToken = await getSidecarToken();
    // Attach from the last seq we saw; with none yet (dropped before the
    // first bus event), from 0 so nothing is missed. The replay can include
    // the chat's history and the prompt's own entry; the sidecar only sends
    // queued messages as user_message, so neither comes back as a bubble.
    // A resume follows on from where the loaded chat's saved text ends (else from now).
    const after = lastSeq ?? (body.resume ? body.resume_after : 0);
    const url = u(`/api/chats/${liveChatId}/run/live`) + (after === undefined ? "" : `?after=${after}`);
    let resp: Response;
    try {
      resp = await fetch(url, {
        headers: {
          ...clientHeaders(),
          ...(sidecarToken ? { "x-zwork-token": sidecarToken } : {}),
        },
        signal,
      });
    } catch (e) {
      if (signal?.aborted) throw e;
      return false;
    }
    if (!resp.ok || !resp.body) return false;
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let buf = "";
    let headerSeen = false;
    const consume = (frame: string) => {
      for (const line of frame.split("\n")) {
        if (!line.startsWith("data:")) continue;
        const data = line.slice(5).trim();
        if (!data) continue;
        let evt: any;
        try {
          evt = JSON.parse(data);
        } catch {
          continue;
        }
        if (evt?.type === "run_state") {
          headerSeen = true;
          if (!evt.live) {
            runGone = true;
            // No live run (finished while we were disconnected).
            void reader.cancel().catch(() => {});
            return;
          }
          return;
        }
        noteEvent(evt);
        // After a break, `settled` says it's over, once the reply is whole on screen.
        if (sawTerminal && dropped) return;
        onEvent(evt as StreamEvent);
      }
    };
    while (true) {
      const { done, value } = await reader.read().catch(() => ({ done: true, value: undefined }));
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      let idx: number;
      while ((idx = buf.indexOf("\n\n")) >= 0) {
        const frame = buf.slice(0, idx);
        buf = buf.slice(idx + 2);
        consume(frame);
      }
    }
    if (buf.trim()) {
      consume(buf);
    }
    return headerSeen;
  };

  // Show the reply as it was saved, once the engine has finished with it.
  const catchUp = async () => {
    for (let tries = 0; liveChatId && tries < 10; tries++) {
      const chat = await api.getChat(liveChatId).catch(() => null);
      if (chat && !chat.running) return onEvent({ type: "caught_up", chat });
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
  };

  // True when there is nothing left to follow. "Not running" counts the second
  // time: an engine that just restarted needs a moment to pick replies up again.
  let gone = 0;
  const settled = async (): Promise<boolean> => {
    if (sawServerError) return true;
    if (!sawTerminal && !(runGone && sawEvent && ++gone > 1)) return false;
    if (dropped) {
      await catchUp();
      onEvent({ type: "end" });
    }
    return true;
  };

  if (body.resume) {
    for (let tries = 0; tries < 5; tries++) {
      const attached = await attachLive();
      if (sawTerminal || sawServerError) return;
      if (!attached || runGone) break;
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
    if (runGone) await catchUp();
    onEvent({ type: "end" } as StreamEvent);
    return;
  }

  while (true) {
    try {
      if (IS_TAURI) {
        await api.waitForBackend(attemptedRecovery ? 30 : 12).catch(() => {});
      }
      // Once anything has come back, the engine has the message: from then on
      // only follow its reply. Sending again would ask, and bill, twice.
      if (!sawEvent || !liveChatId) {
        await readStream();
        if (!sawTerminal) return; // refused or failed, and it said so
      } else if (!(await attachLive())) throw new Error("The engine didn't answer.");
      if (await settled()) return;
      // The attachment itself dropped without a terminal event: try again after
      // a beat (never hot-loop a server accepting then dropping connections).
      await new Promise((resolve) => setTimeout(resolve, 1000));
    } catch (error) {
      if (error instanceof DOMException && error.name === "AbortError") {
        throw error;
      }
      if (sawTerminal || sawServerError) {
        return;
      }
      dropped = true;
      // Let the app check right away whether the engine is down, so the
      // offline banner doesn't wait for every retry below (about 15 s).
      onEvent({ type: "connection_lost" });
      if (IS_TAURI && !sawEvent && !attemptedRecovery) {
        attemptedRecovery = true;
        onEvent({ type: "status", text: "Reconnecting" });
        // Not forced: a healthy backend is left alone, so a network blip doesn't end other chats.
        await invokeBackendCommand("restart_backend", { force: false });
        await api.waitForBackend(30).catch(() => {});
        continue;
      }

      // Follow the still-running reply right away, without the wait below.
      if (await attachLive()) {
        if (await settled()) return;
        await new Promise((resolve) => setTimeout(resolve, 1000));
        continue;
      }

      if (retryCount >= 5) {
        console.warn("chat stream lost after retries", error);
        // Every retry failed and nothing ever came back: the backend may pass its
        // health check but not serve chats. Closing the window only hides it, so restart it here.
        const restarted = IS_TAURI && !sawEvent && (await invokeBackendCommand("restart_backend", { force: true }));
        onEvent({
          type: "error",
          text: restarted
            ? "zWork got stuck on this reply and restarted itself. Send your message again."
            : "zWork lost track of this reply. Try again. If it keeps happening, quit zWork from its icon in the menu bar or system tray, then open it again.",
        });
        onEvent({ type: "end" });
        return;
      }

      retryCount++;
      onEvent({
        type: "status",
        text: `Lost connection. Reconnecting (attempt ${retryCount}/5)...`,
      });
      await new Promise((resolve) => setTimeout(resolve, Math.min(1000 * retryCount, 5000)));
      continue;
    }
  }
}

// --- Quick control (sidecar `pilot`) ---

/** A spot on screen, in the driver's screen units (points on a Mac, pixels elsewhere). */
export interface PilotFrame {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type PilotMode = "guide" | "act";

export type PilotEvent =
  | { type: "read"; app: string; window: string; elements: number }
  | { type: "step"; action: string }
  | { type: "result"; action: string; ok: boolean; message: string }
  | { type: "ask"; id: string; action: string; reason: string; frame: PilotFrame | null }
  | { type: "blocked"; action: string; reason: string }
  | { type: "point"; element: number; label: string; frame: PilotFrame | null }
  | { type: "say"; text: string }
  | { type: "done"; text: string }
  | { type: "error"; message: string }
  | { type: "end" };

/** Runs one quick-control task and calls `onEvent` for each event, ending with `end`. */
export async function runPilot(
  task: string,
  mode: PilotMode,
  onEvent: (e: PilotEvent) => void,
  signal?: AbortSignal,
): Promise<void> {
  let resp: Response;
  try {
    resp = await localFetch("/api/pilot/run", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ task, mode }),
      signal,
    });
  } catch (e) {
    if (signal?.aborted) return onEvent({ type: "end" });
    onEvent({ type: "error", message: "zWork's engine isn't running. Open zWork and try again." });
    return onEvent({ type: "end" });
  }
  if (!resp.ok || !resp.body) {
    onEvent({ type: "error", message: "Quick control couldn't start. Try again in a moment." });
    return onEvent({ type: "end" });
  }
  const reader = resp.body.getReader();
  const decoder = new TextDecoder();
  let buf = "";
  let ended = false;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      let idx: number;
      while ((idx = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, idx).trim();
        buf = buf.slice(idx + 1);
        if (!line.startsWith("data:")) continue;
        try {
          const ev = JSON.parse(line.slice(5).trim()) as PilotEvent;
          if (ev.type === "end") ended = true;
          onEvent(ev);
        } catch {
          /* a malformed line: skip it */
        }
      }
    }
  } catch {
    /* aborted or the connection dropped: end below */
  }
  if (!ended) onEvent({ type: "end" });
}

/** Stops the running quick-control task; any open question counts as no. */
export async function stopPilot(): Promise<void> {
  await localFetch("/api/pilot/stop", { method: "POST" }).catch(() => {});
}

/** Answers a quick-control question about a risky step. */
export async function answerPilot(id: string, allow: boolean): Promise<void> {
  await localFetch("/api/pilot/answer", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ id, allow }),
  }).catch(() => {});
}
