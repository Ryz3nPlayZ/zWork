/**
 * Settings search: matches page names and the settings on each page,
 * including the everyday words people use for them ("zoom" finds Interface
 * size, "dark mode" finds Theme). Scoring adapted from Freebuff
 * (common/src/util/settings-search.ts, Apache-2.0).
 *
 * A topic's label must be the setting's visible label: the Settings page
 * scrolls to the element showing that text.
 */

export type SettingsPage =
  | "profile"
  | "account"
  | "usage"
  | "general"
  | "appearance"
  | "notifications"
  | "shortcuts"
  | "voice"
  | "models"
  | "memory"
  | "computer"
  | "connectors"
  | "skills"
  | "privacy"
  | "help";

type Topic = { label: string; keywords: string; desktop?: boolean };

export const SETTINGS_TOPICS: Record<SettingsPage, Topic[]> = {
  profile: [
    { label: "What should zWork call you?", keywords: "name nickname change my name called first name" },
    { label: "What do you do?", keywords: "job work role occupation student career" },
    { label: "What else should zWork know about you?", keywords: "about me bio background personal context instructions" },
    { label: "How should zWork reply?", keywords: "tone style language format replies answers custom instructions" },
  ],
  account: [{ label: "Account", keywords: "sign in sign out login google sync email" }],
  usage: [
    { label: "Usage & plan", keywords: "usage analytics allowance limit quota plan billing upgrade pro max subscription messages" },
  ],
  general: [
    { label: "Default model", keywords: "ai model new chats pick switch" },
    { label: "Backup models", keywords: "fallback spare out of credit busy rate limit second model" },
    { label: "Open zWork when you log in", keywords: "launch at login startup start automatically boot background", desktop: true },
    { label: "Show Finance", keywords: "sidebar finance money budget crew hide" },
    { label: "Prompt templates", keywords: "templates snippets slash commands saved prompts" },
    { label: "Show a companion on your desktop", keywords: "companion crewmate floating overlay pet", desktop: true },
  ],
  notifications: [
    { label: "When a task finishes", keywords: "notify notification alert done finished banner", desktop: true },
    { label: "When zWork needs your OK", keywords: "notify approval question permission waiting", desktop: true },
    { label: "Scheduled task results", keywords: "notify scheduled inbox results", desktop: true },
    { label: "Play a sound", keywords: "sound chime audio notification", desktop: true },
  ],
  shortcuts: [
    { label: "Keyboard shortcuts", keywords: "hotkeys keybindings keys cheatsheet" },
    { label: "Keyboard shortcut", keywords: "hotkey keybinding shortcut overlay chatbox summon", desktop: true },
  ],
  voice: [
    { label: "Spoken language", keywords: "dictation voice speech talk microphone mic language" },
    { label: "Word fixes", keywords: "dictation words names spelling corrections replace vocabulary" },
    { label: "Voice glow", keywords: "dictation glow light rainbow microphone" },
  ],
  connectors: [
    { label: "Connected apps", keywords: "connectors integrations gmail google drive slack notion calendar apps connect mcp" },
  ],
  skills: [{ label: "Skills", keywords: "skills teach how to task playbook" }],
  help: [
    { label: "zWork updates", keywords: "update check new version upgrade install", desktop: true },
    { label: "Guides", keywords: "help how to tutorial learn documentation" },
    { label: "Report a problem", keywords: "problem bug help error support contact feedback crash send logs", desktop: true },
    { label: "Office file support", keywords: "built-in tools python node runtime install set up word excel powerpoint pdf", desktop: true },
    { label: "Welcome screen", keywords: "onboarding redo start over setup intro" },
    { label: "Version", keywords: "update about release number" },
  ],
  appearance: [
    { label: "Theme", keywords: "dark mode light mode system auto preset colors palette look" },
    { label: "Colors", keywords: "accent surface text custom color picker brand" },
    { label: "More palettes", keywords: "color scheme catppuccin dracula nord gruvbox solarized tokyo github monokai" },
    { label: "Saved themes", keywords: "save preset my theme custom keep" },
    { label: "Interface size", keywords: "font text size zoom scale bigger smaller icons readable" },
    { label: "Wallpaper", keywords: "background image picture photo gradient custom upload" },
    { label: "Wallpaper opacity", keywords: "background fade strength dim" },
    { label: "Wallpaper blur", keywords: "background soften frosted" },
    { label: "Fade", keywords: "gradient fade direction position edge wallpaper" },
    { label: "Panel opacity", keywords: "transparency see through glass chat panel sidebar readable" },
    { label: "Panel blur", keywords: "glass frosted blur transparency" },
    { label: "Surface style", keywords: "3d flat depth highlight shadow cards" },
    { label: "Sidebar translucency", keywords: "glass vibrancy desktop blur sidebar", desktop: true },
    { label: "Dithering", keywords: "pixel retro bayer pattern size color levels invert image" },
    { label: "Import and export", keywords: "theme file save share copy paste backup" },
  ],
  computer: [
    { label: "Desktop control", keywords: "permissions computer control your apps accessibility mac allow zwork desktop control", desktop: true },
    { label: "Control your apps", keywords: "accessibility permission click type mouse keyboard", desktop: true },
    { label: "See your screen", keywords: "screen recording screenshot permission", desktop: true },
    { label: "Chrome extension", keywords: "browser chrome web extension connect", desktop: true },
    { label: "Skip the check before risky actions", keywords: "approve approval confirm delete destructive ask safety", desktop: true },
  ],
  privacy: [
    { label: "Share usage stats", keywords: "analytics telemetry tracking opt out data collected anonymous" },
    { label: "What passes through zWork", keywords: "server copy collected stored content messages delete" },
    { label: "Clear saved copy of chats", keywords: "cache clear reset local storage" },
    { label: "Privacy Policy", keywords: "policy legal data" },
    { label: "Terms of Service", keywords: "terms legal" },
  ],
  memory: [
    { label: "Remember things between chats", keywords: "memory remember forget turn off on recall learn about me" },
    { label: "Saved memories", keywords: "memories edit delete add preferences people decisions facts" },
    { label: "Forget everything", keywords: "delete all memories clear wipe reset memory" },
  ],
  models: [
    { label: "Models", keywords: "add model provider api key openai anthropic google openrouter ollama protocol advanced own" },
    { label: "Use your ChatGPT subscription", keywords: "chatgpt subscription plan sign in codex openai account" },
    { label: "Use OpenCode", keywords: "opencode open code ai app on this computer own account model" },
    { label: "Accounts on this computer", keywords: "ai apps claude code codex installed reuse rescan integrations" },
    { label: "Use the API key from Claude Code", keywords: "claude account sign in login reuse credentials anthropic" },
  ],
};

export function normalize(value: string): string {
  return value
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

// A single missing, extra, or mistyped letter; short words must match literally.
function nearWord(query: string, word: string): boolean {
  if (query.length < 4 || Math.abs(query.length - word.length) > 1) return false;
  let edits = 0;
  for (let i = 0, j = 0; i < query.length || j < word.length; ) {
    if (query[i] === word[j]) {
      i++;
      j++;
      continue;
    }
    if (++edits > 1) return false;
    if (query.length >= word.length) i++;
    if (word.length >= query.length) j++;
  }
  return true;
}

function score(query: string, label: string, keywords = ""): number {
  const name = normalize(label);
  if (name === query) return 100;
  if (name.startsWith(query)) return 90;
  if (name.includes(query)) return 80;
  const words = normalize(`${label} ${keywords}`).split(" ");
  let fuzzy = false;
  for (const token of query.split(" ")) {
    if (words.some((w) => w.startsWith(token))) continue;
    if (!words.some((w) => nearWord(token, w))) return 0;
    fuzzy = true;
  }
  return fuzzy ? 10 : 50;
}

export interface SearchHit<P extends string> {
  page: P;
  /** The matched setting's label, when it beat the page name. */
  detail?: string;
}

/** Best match per page, best pages first. An empty query lists every page. */
export function searchSettings<P extends SettingsPage>(
  query: string,
  pages: { id: P; label: string }[],
  desktop: boolean,
): SearchHit<P>[] {
  const q = normalize(query);
  if (!q) return query.trim() ? [] : pages.map((p) => ({ page: p.id }));
  return pages
    .map((p) => {
      let best = score(q, p.label);
      let detail: string | undefined;
      for (const t of SETTINGS_TOPICS[p.id]) {
        if (t.desktop && !desktop) continue;
        const v = score(q, t.label, `${p.label} ${t.keywords}`);
        if (v > best) {
          best = v;
          // A topic named like its page still counts through its keywords; it just adds no second line.
          detail = t.label !== p.label ? t.label : undefined;
        }
      }
      return { page: p.id, detail, score: best };
    })
    .filter((r) => r.score > 0)
    .sort((a, b) => b.score - a.score)
    .map(({ page, detail }) => ({ page, detail }));
}
