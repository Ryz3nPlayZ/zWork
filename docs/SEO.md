# Search and AI answers (SEO and AEO)

Written 2026-12-20. How tryzwork.app gets found on Google and cited by ChatGPT, Claude, Perplexity and Google's AI Overviews, and which searches we go after.

## What decides it in late 2026

- **AI answers are built on ordinary search ranking.** Google says its AI Overviews and AI Mode use the same ranking and quality systems as normal results, that no special markup or "AI version" of a page is needed, and that llms.txt is not used by Google Search ([Google's guide](https://developers.google.com/search/docs/fundamentals/ai-optimization-guide)). AEO is SEO plus being easy to quote.
- **Most AI crawlers don't run JavaScript.** GPTBot, ClaudeBot and PerplexityBot fetch the HTML and stop ([Vercel's measurements](https://vercel.com/blog/the-rise-of-the-ai-crawler)). Until PR #591 every page on tryzwork.app was an empty `<div id="root">`, so those assistants could not read anything about zWork. Fixed by prerendering every page to HTML at build time.
- **Mass-produced pages get demoted.** Google's scaled content abuse policy covers pages made in bulk mainly to rank, AI-written or not, and since May 2026 it explicitly covers attempts to steer AI answers. Thin pages per keyword variation, doorway pages, hidden text, fake reviews or ratings and bought links are out. They also risk the whole domain, which matters more than any single keyword.
- **What gets quoted:** a direct answer in the first lines under a question-shaped heading, specific steps, honest comparisons with dates, and facts that are easy to check. Original data (a survey or measured results) is the strongest citation magnet we don't have yet.
- **llms.txt** is cheap and harmless but has almost no measured effect on citations. We publish one generated from the page list and FAQ, and don't count on it.

## What's on the site

| Piece | Where | Status |
|---|---|---|
| Every page prerendered to real HTML | `site/scripts/prerender.mjs`, `site/src/entry-server.tsx` | PR #591 |
| Per-page title, description, canonical, Open Graph | `site/src/lib/seo.ts` | PR #591 |
| Structured data: Organization, SoftwareApplication (plans, no ratings), FAQPage | `prerender.mjs` | PR #591 |
| `sitemap.xml`, `robots.txt` (all crawlers allowed), `llms.txt`, real 404 | build output, `site/public/robots.txt` | PR #591 |
| Guides and comparison pages | `site/content/guides/*.md`, `/guides` | content PR, published when Zemu says yes |

## Keyword map

No keyword tool is connected, so there are no search volumes here. Difficulty is a judgment from who ranks today (big brands and review sites mean hard). Treat both columns as estimates and replace them with Search Console data after a month.

### 1. Brand (must win, easy)

| Searches | Page |
|---|---|
| zwork, zwork ai, zwork app, zwork download, tryzwork | `/`, `/download` |
| zwork pricing, is zwork free | `/pricing` |
| zwork open source, zwork github | `/open-source` |

### 2. Jobs zWork does (long tail, best odds)

People search for the chore, not for "AI agent". Each guide answers the chore by hand first (Excel steps, templates), then shows the zWork version. This is where a small site can beat big ones.

| Searches | Difficulty | Page |
|---|---|---|
| bank statement to expense report, bank csv to expense report excel, categorize bank transactions in excel | medium | `/guides/bank-statement-to-expense-report` |
| extract data from pdf invoices to excel, pdf invoices to spreadsheet, invoice data extraction ai | medium | `/guides/pdf-invoices-to-excel` |
| compare two excel sheets for differences, reconcile two spreadsheets, find mismatches between two lists excel | medium-hard | `/guides/compare-two-spreadsheets` |
| payment reminder email template, how to chase unpaid invoices, overdue invoice email | hard (templates are crowded) | `/guides/chase-unpaid-invoices` |
| automate weekly status report, weekly client update email, weekly report from email and spreadsheet | medium | `/guides/automate-weekly-report` |
| fill word template from excel, generate documents from a template, mail merge alternative | medium | `/guides/fill-word-template-from-excel` |
| schedule ai tasks, recurring ai tasks, ai that runs every week | low-medium | `/guides/schedule-recurring-ai-tasks` |
| use ai without uploading files, ai on local files, private ai for documents | medium | `/guides/ai-on-your-files-without-uploading` |
| bring your own api key, byok ai app, use claude or openai api key in an app | low-medium | `/guides/bring-your-own-ai-key` |
| combine multiple excel files into one, merge csv files, combine sheets from multiple workbooks | medium | `/guides/combine-excel-files` |
| remove duplicates in excel, find duplicate rows, fuzzy duplicates excel | hard (crowded) | `/guides/remove-duplicates-excel` |
| clean data in excel, clean up csv export, fix numbers stored as text | medium | `/guides/clean-up-messy-spreadsheet` |
| receipts to spreadsheet, scan receipts into excel, receipt tracker | medium | `/guides/receipts-to-spreadsheet` |
| timesheet to invoice, invoice from hours worked, freelance invoice from timesheet | low-medium | `/guides/timesheet-to-invoice` |
| monthly sales report excel, sales report template, month over month pivot table | medium-hard | `/guides/monthly-sales-report-excel` |
| cash flow forecast small business, 13 week cash flow template | medium | `/guides/cash-flow-forecast-small-business` |
| month end close checklist small business, bookkeeping month end | medium | `/guides/month-end-close-checklist` |
| meeting notes to action items, follow up email after meeting template | medium | `/guides/meeting-notes-to-action-items` |
| summarize pdf with ai, summarize contract ai, summarize long document | hard | `/guides/summarize-long-pdf` |
| daily email summary, gmail daily digest ai, summarize my inbox | medium | `/guides/daily-email-digest` |
| batch rename files mac, bulk rename windows powerrename, rename files by content | medium | `/guides/bulk-rename-and-organize-files` |
| convert pdf to editable word, scanned pdf to word | hard (crowded) | `/guides/pdf-to-editable-word` |
| ai excel formula, chatgpt excel formulas, ai write xlookup | medium | `/guides/ai-excel-formulas` |
| competitor research small business, competitor analysis template | medium | `/guides/competitor-research-report` |
| local ai model on documents, ollama for documents, private ai offline | medium | `/guides/use-a-local-ai-model-on-your-files` |

### 3. Comparisons and alternatives (high intent)

Searchers are already shopping. Pages must be fair, dated and checkable, or they get ignored by readers and by AI answers alike. Don't print competitors' prices (they change; see `POSITIONING.md`).

| Searches | Difficulty | Page |
|---|---|---|
| claude cowork alternative, open source claude cowork, cowork with other models | medium | `/guides/claude-cowork-alternative` |
| chatgpt agent alternative, chatgpt agent local files, chatgpt tasks alternative | hard | `/guides/chatgpt-agent-alternative` |
| manus alternative, manus credits alternative, manus desktop alternative | medium | `/guides/manus-alternative` |
| zapier vs ai agent, zapier alternative ai, ai automation for small business | medium | `/guides/zapier-vs-ai-agent` |
| copilot in excel alternative, copilot excel multiple files | medium | `/guides/copilot-in-excel-alternative` |

### 4. Category (hard, earn over time)

desktop ai agent, ai assistant for office work, open source ai agent app, ai agent with local models (ollama), ai agent that uses your computer. These are won by the home, features and open-source pages plus links from the guides, not by new pages per phrase.

## Next, in order

1. **Zemu:** verify tryzwork.app in Google Search Console and Bing Webmaster Tools (Bing also feeds ChatGPT search and Copilot), submit `https://tryzwork.app/sitemap.xml`, and check Search Console's "generative AI" report after a few weeks.
2. **Zemu:** the GitHub repo's website field points to `www.tryzwork.app`, but only `tryzwork.app` is attached to the Vercel project. Either add `www` as a redirect domain in Vercel or change the repo's website field, so the link from GitHub lands.
3. Publish the guides (content PR) and add two or three a week from the map, each one checked by hand, not in bulk.
4. Original data: a short survey of how long people spend on weekly paperwork, published as a report page. Needs a real audience to answer it; don't publish numbers we didn't collect.
5. Real mentions: a launch post (Show HN, Product Hunt) and listings in open-source AI tool directories, done by Zemu under their own name. No paid links, no posting as fake users.
