/** Canonical origin of the marketing site. */
export const ORIGIN = "https://tryzwork.app";

/** Title and search snippet for each page; the prerender writes them into that page's HTML. */
export const PAGES: Record<string, { title: string; description: string }> = {
  "/": {
    title: "zWork: the AI assistant that does your weekly paperwork",
    description:
      "zWork is an AI assistant on your computer for the reports, spreadsheets and emails you redo every week. It works on your own files, hands back real Excel and Word files, runs on a schedule and asks before anything is sent. Free to start, $12 Pro.",
  },
  "/features": {
    title: "zWork features: scheduled AI tasks, approvals and any AI model",
    description:
      "Show zWork a job once and it runs it on a schedule: weekly reports, invoices, timesheets. It asks before it sends or deletes anything, and works with hosted models or your own key from Anthropic, OpenAI, Google and 200+ providers.",
  },
  "/pricing": {
    title: "zWork pricing: free, Pro $12 a month, Max $50 a month",
    description:
      "zWork is free to use with every tool, skill and connector. Pro ($12 a month) and Max ($50 a month) add more hosted-model messages and tasks at once. Bring your own AI key and the free plan has no message limits beyond your provider's.",
  },
  "/open-source": {
    title: "zWork is open source (MIT): the whole AI assistant on GitHub",
    description:
      "zWork is MIT licensed. The desktop app, the agent and the local backend are on GitHub, with every tool it can use and every instruction it gives the model, for anyone to read.",
  },
  "/download": {
    title: "Download zWork for Mac, Windows and Linux (free)",
    description:
      "Download the zWork desktop app for macOS (Apple silicon and Intel), Windows (from the Microsoft Store) or Linux. Free, no account needed with your own AI key.",
  },
  "/changelog": {
    title: "zWork changelog: what's new in each release",
    description: "Every zWork update in plain words: new features, improvements and fixes for each release of the desktop app.",
  },
  "/guides": {
    title: "Guides: weekly reports, spreadsheets and emails, step by step · zWork",
    description:
      "How to turn bank exports into expense reports, PDF invoices into spreadsheets, chase unpaid invoices and automate weekly reports, by hand or with zWork, plus comparisons with other AI assistants.",
  },
  "/privacy": {
    title: "zWork privacy policy",
    description:
      "What zWork keeps on your computer, what it sends to AI models and to zWork, who else receives it, how long it is kept and how to have it deleted.",
  },
  "/terms": {
    title: "zWork terms of service",
    description: "The rules for using the zWork app, zWork accounts and zWork's own AI models: your account, paid plans, connected apps and what we are responsible for.",
  },
};
