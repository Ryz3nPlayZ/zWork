//! The Skills storefront: browse and add skills from skills.sh.
//!
//! skills.sh is an open directory of Agent Skills (the same SKILL.md format
//! zWork loads). Its documented v1 API needs a Vercel-issued token, so this
//! uses the two public endpoints its MIT-licensed `skills` CLI calls:
//! `GET /api/search?q=` (names and install counts) and
//! `GET /api/download/{owner}/{repo}/{skill}` (every file of one skill).
//! Both are rate-limited per IP, so answers are cached.
//!
//! An added skill lands in the user's zWork skills folder
//! (`<ZWORK_HOME>/skills/<name>/`) with a `.zwork-source.json` note of where
//! it came from; only skills with that note can be removed from the app.

use crate::http_body::{self, CappedBody};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::harness::skills::parse_frontmatter;

const BASE: &str = "https://skills.sh";
const SEARCH_TTL: Duration = Duration::from_secs(10 * 60);
const DOWNLOAD_TTL: Duration = Duration::from_secs(30 * 60);
/// A skill bigger than this is almost certainly not instructions for paperwork.
const MAX_TOTAL_BYTES: usize = 5 * 1024 * 1024;
const MAX_FILES: usize = 200;
/// The download reply: every file JSON-escaped, so allow it twice the total.
const MAX_DOWNLOAD_BYTES: usize = 2 * MAX_TOTAL_BYTES;
/// Search results shown at once; each is fetched for its description.
const SEARCH_SHOWN: usize = 18;
pub const SOURCE_FILE: &str = ".zwork-source.json";

/// One shelf of the storefront: hand-picked skills with descriptions in plain
/// words (search results carry none), plus the skills.sh searches that fill
/// "More on skills.sh" below them. `stems` keep only results named for the
/// category; skills.sh pads its answers with developer tools.
struct Category {
    key: &'static str,
    title: &'static str,
    picks: &'static [(&'static str, &'static str, &'static str)],
    queries: &'static [&'static str],
    stems: &'static [&'static str],
}

/// skills.sh's leaderboard and curated lists need a Vercel-issued token, so
/// browsing is built from these picks and its public search. Every pick was
/// checked against skills.sh on 2026-12-16: it downloads and has a SKILL.md
/// at its root.
const CATEGORIES: &[Category] = &[
    Category {
        key: "popular",
        title: "Popular",
        picks: &[
            ("coreyhaines31/marketingskills/copywriting", "Copywriting", "Writes and rewrites web pages, headlines and pitches so they say one clear thing."),
            ("blader/humanizer/humanizer", "Sound like you", "Takes the stiff, AI-sounding edges off a draft so it reads like a person wrote it."),
            ("jimliu/baoyu-skills/baoyu-infographic", "Infographics", "Turns an article or notes into an infographic, with a choice of layouts and styles."),
            ("jimliu/baoyu-skills/baoyu-translate", "Translate well", "Translates documents and articles in steps, checking the result reads naturally."),
            ("paramchoudhary/resumeskills/cover-letter-generator", "Cover letters", "Writes a cover letter that matches your CV to a job description."),
            ("composiohq/awesome-claude-skills/invoice-organizer", "File your receipts", "Reads messy invoice and receipt files, renames them the same way and sorts them for tax time."),
            ("affaan-m/ecc/literature-review", "Literature reviews", "Plans a search, screens sources and writes up what the research says, with citations."),
            ("szeyu/vibe-study-skills/flashcard-creator", "Flashcards", "Makes flashcards from your notes for spaced repetition, ready to import into Anki."),
        ],
        queries: &[],
        stems: &[],
    },
    Category {
        key: "writing",
        title: "Writing",
        picks: &[
            ("blader/humanizer/humanizer", "Sound like you", "Takes the stiff, AI-sounding edges off a draft so it reads like a person wrote it."),
            ("coreyhaines31/marketingskills/copy-editing", "Copy editing", "Tightens and proofreads text you already have, line by line, without rewriting it."),
            ("phuryn/pm-skills/grammar-check", "Grammar check", "Finds grammar, logic and flow problems and suggests small fixes."),
            ("affaan-m/ecc/article-writing", "Articles and newsletters", "Writes blog posts, guides and newsletter issues in a voice learned from your examples."),
            ("sickn33/agentic-awesome-skills/professional-proofreader", "Proofreading", "A careful proofread for spelling, punctuation, consistency and tone."),
            ("coreyhaines31/marketingskills/copywriting", "Copywriting", "Writes and rewrites web pages, headlines and pitches so they say one clear thing."),
            ("jimliu/baoyu-skills/baoyu-translate", "Translate well", "Translates documents and articles in steps, checking the result reads naturally."),
        ],
        queries: &["proofread", "humanizer", "writing", "grammar"],
        stems: &["proof", "human", "writ", "gramm", "edit", "essay", "story"],
    },
    Category {
        key: "research",
        title: "Research",
        picks: &[
            ("affaan-m/ecc/literature-review", "Literature reviews", "Plans a search, screens sources and writes up what the research says, with citations."),
            ("k-dense-ai/scientific-agent-skills/literature-review", "Systematic reviews", "Systematic and narrative reviews drawing on PubMed, arXiv and Semantic Scholar."),
            ("shubhamsaboo/awesome-llm-apps/fact-checker", "Fact checking", "Checks the claims in a text against sources and says which hold up."),
            ("k-dense-ai/scientific-agent-skills/citation-management", "Citations", "Finds papers, checks their details and formats your references."),
            ("bytedance/deer-flow/academic-paper-review", "Read a paper", "Summarises and critiques an academic paper: what it claims, how, and how well."),
        ],
        queries: &["literature review", "fact check", "citation", "research"],
        stems: &["litera", "fact", "citat", "research", "paper"],
    },
    Category {
        key: "documents",
        title: "Documents and slides",
        picks: &[
            ("anthropics/skills/pdf", "PDF files", "Read, fill in, merge and split PDFs."),
            ("anthropics/skills/docx", "Word documents", "Write and edit Word documents, tracked changes included."),
            ("anthropics/skills/pptx", "Slide decks", "Make and edit PowerPoint presentations."),
            ("claude-office-skills/skills/contract-review", "Contract review", "Reads a contract, flags the risky parts and says what's missing."),
            ("claude-office-skills/skills/pdf-to-docx", "PDF to Word", "Turns a PDF into a Word document you can edit."),
        ],
        queries: &["pdf", "docx", "presentation", "contract"],
        stems: &["pdf", "docx", "word", "slide", "present", "contract", "pptx"],
    },
    Category {
        key: "spreadsheets",
        title: "Spreadsheets",
        picks: &[
            ("anthropics/skills/xlsx", "Spreadsheets", "Build and fix Excel sheets with formulas and charts."),
            ("claude-office-skills/skills/data-analysis", "Make sense of data", "Finds the story in a spreadsheet or CSV and builds charts and a short report."),
            ("claude-office-skills/skills/excel-automation", "Excel chores", "Cleans, merges and reshapes Excel files that would take an afternoon by hand."),
        ],
        queries: &["spreadsheet", "excel", "data analysis"],
        stems: &["sheet", "excel", "xlsx", "csv"],
    },
    Category {
        key: "design",
        title: "Design",
        picks: &[
            ("anthropics/skills/canvas-design", "Posters and visuals", "Design posters and simple visuals as images or PDFs."),
            ("jimliu/baoyu-skills/baoyu-infographic", "Infographics", "Turns an article or notes into an infographic, with a choice of layouts and styles."),
            ("claude-office-skills/skills/infographic", "Plan an infographic", "Works out what an infographic should say and how to lay it out."),
            ("rknall/claude-skills/svg-logo-designer", "Logos", "Draws a few logo options from a short description, as files you can scale."),
        ],
        queries: &["infographic", "poster", "logo"],
        stems: &["infog", "poster", "logo", "flyer"],
    },
    Category {
        key: "study",
        title: "Study",
        picks: &[
            ("szeyu/vibe-study-skills/flashcard-creator", "Flashcards", "Makes flashcards from your notes for spaced repetition, ready to import into Anki."),
            ("jackjin1997/clawforge/language-learning", "Learn a language", "A patient tutor for any language: conversation, vocabulary and grammar drills."),
            ("lyndonkl/claude/memory-retrieval-learning", "Remember what you learn", "Builds a study plan around spaced repetition and practice testing."),
            ("anthropics/k12-teacher-skills/k12-lesson-plan-creation", "Lesson plans", "Builds a lesson plan for a subject and grade, with activities and checks for understanding."),
        ],
        queries: &["flashcard", "language learning", "lesson plan", "study"],
        stems: &["flash", "langu", "lesson", "study", "tutor", "learn"],
    },
    Category {
        key: "money",
        title: "Personal finance",
        picks: &[
            ("ailabs-393/ai-labs-claude-skills/finance-manager", "Where your money goes", "Reads your bank exports and shows where the money went, with charts and tips."),
            ("curiositech/some_claude_skills/personal-finance-coach", "Money coach", "Talks through saving, investing and retirement with the maths shown."),
            ("joellewis/finance_skills/debt-management", "Pay off debt", "Compares ways to pay down debt, like snowball and avalanche, for your numbers."),
            ("composiohq/awesome-claude-skills/invoice-organizer", "File your receipts", "Reads messy invoice and receipt files, renames them the same way and sorts them for tax time."),
            ("claude-office-skills/skills/expense-report", "Expense reports", "Turns receipts and notes into a tidy expense report with categories and totals."),
        ],
        queries: &["personal finance", "budget", "expense"],
        stems: &["financ", "budget", "expens", "debt", "saving", "money"],
    },
    Category {
        key: "travel",
        title: "Travel",
        picks: &[
            ("onewave-ai/claude-skills/itinerary-optimizer", "Plan the route", "Orders a multi-stop trip sensibly, with travel times, bookings and some slack."),
            ("moonlight-lupin/agent-skills/travel-itinerary", "Trip itinerary", "Keeps a trip's flights, hotels and plans in one itinerary you can share."),
            ("affaan-m/ecc/visa-doc-translate", "Visa paperwork", "Translates bank, job and income certificates for a visa application into English."),
        ],
        queries: &["itinerary", "travel", "trip planner"],
        stems: &["itiner", "travel", "trip", "vacat"],
    },
    Category {
        key: "health",
        title: "Health",
        picks: &[
            ("onewave-ai/claude-skills/workout-program-designer", "Workout plans", "A training plan for your goal, at home or at the gym, that builds week by week."),
            ("mary4data/clawbee/meal-planner", "Meal planning", "Plans a week of dinners from what's in the fridge and your budget, with a shopping list."),
            ("ailabs-393/ai-labs-claude-skills/nutritional-specialist", "Food and nutrition", "Answers food questions and suggests meals and recipes that fit your diet."),
            ("h1an1/health-coach/health-coach", "Health coach", "Keeps track of meals, exercise and body measurements and spots trends."),
        ],
        queries: &["workout", "meal plan", "nutrition", "fitness"],
        stems: &["workout", "meal", "nutri", "fitnes", "health", "diet"],
    },
    Category {
        key: "work",
        title: "Work",
        picks: &[
            ("github/awesome-copilot/meeting-minutes", "Meeting minutes", "Writes short, actionable minutes: decisions, and action items with owners and dates."),
            ("refoundai/lenny-skills/personal-productivity", "Get on top of things", "Helps when there's too much on: priorities, focus and a plan for the week."),
            ("paramchoudhary/resumeskills/resume-tailor", "Tailor your CV", "Adjusts your CV for a specific job posting without making anything up."),
            ("paramchoudhary/resumeskills/cover-letter-generator", "Cover letters", "Writes a cover letter that matches your CV to a job description."),
            ("paramchoudhary/resumeskills/interview-prep-generator", "Interview prep", "Turns your CV into stories, likely questions and talking points for an interview."),
            ("claude-office-skills/skills/proposal-writer", "Proposals", "Drafts a persuasive proposal for a client, partner or funder from your notes."),
        ],
        queries: &["meeting notes", "resume", "cover letter", "productivity"],
        stems: &["meeting", "minute", "resume", "cover", "interv", "product", "propos"],
    },
    Category {
        key: "small-business",
        title: "Small business",
        picks: &[
            ("anthropics/knowledge-work-plugins/invoice-chase", "Chase unpaid invoices", "Writes reminder emails for overdue invoices, from a gentle nudge to a firm final notice, in your tone."),
            ("claude-office-skills/skills/invoice-generator", "Invoices", "Makes a proper invoice in any currency, with tax worked out."),
            ("onewave-ai/claude-skills/cash-flow-forecaster", "Cash flow forecast", "A 13-week cash forecast from your bank exports, bills and payroll."),
            ("onewave-ai/claude-skills/employee-handbook-builder", "Employee handbook", "Writes an employee handbook from how you actually run things."),
        ],
        queries: &["invoice", "small business", "bookkeeping"],
        stems: &["invoic", "business", "bookkee", "payroll", "cash"],
    },
];

/// Names and sources that mark a skill for software developers. "More on
/// skills.sh" leaves these out; search still finds them.
const DEV_WORDS: &[&str] = &[
    "api", "cli", "sdk", "mcp", "code", "dev", "git", "react", "agent", "debug", "test", "deploy",
    "azure", "aws", "lark", "feishu", "wecom", "supabase", "vercel", "golang", "python", "swift",
    "ios", "flutter", "dart", "expo", "sql", "docker", "kube", "helm", "typescript", "frontend",
    "backend", "engineer", "prompt", "llm", "seo", "schema", "workspace", "notion", "jira",
    "develop", "devrel", "devops", "web", "app", "plugin", "token", "context", "ad",
    "trading", "stock", "animation", "technical", "changelog", "runbook", "firecrawl", "copilot",
    "gmgn", "crypto", "slidev", "hyperframes", "ux", "waf", "blueprint", "axiom", "rigorpilot",
];
/// Collections written for people who write software, whatever the skill is
/// called ("writing-plans" there means planning code).
const DEV_SOURCES: &[&str] = &["mattpocock/skills", "obra/superpowers", "affaan-m/ecc"];
/// "More on skills.sh" under a shelf.
const MORE_SHOWN: usize = 6;

/// Anthropic's Small Business plugin (Apache-2.0), as one pack: the skills
/// that chain into each other for money and paperwork. Left out: its router
/// and onboarding (they route to slash commands and connectors zWork doesn't
/// have) and the marketing and sales skills.
const PACK_REPO: &str = "anthropics/knowledge-work-plugins";
const OFFICE_PACK: &[&str] = &[
    "invoice-chase",
    "ap-processor",
    "pay-the-bills",
    "cash-flow-snapshot",
    "month-end-prep",
    "close-month",
    "payroll-prep",
    "plan-payroll",
    "tax-prep",
    "tax-season-organizer",
    "business-pulse",
    "report-builder",
    "report-pack",
    "inbox-manager",
    "contract-review",
    "proposal-builder",
];
/// The pack's own skills, written for zWork and built into the app, so they
/// don't depend on skills.sh. Reworded from Matt Pocock's skills (MIT):
/// to-questionnaire, handoff and grilling.
const OWN_REPO: &str = "Ryz3nPlayZ/zWork";
const OWN_SKILLS: &[(&str, &str)] = &[
    ("plan-first", include_str!("../office-skills/plan-first/SKILL.md")),
    ("questionnaire", include_str!("../office-skills/questionnaire/SKILL.md")),
    ("handover-note", include_str!("../office-skills/handover-note/SKILL.md")),
];
const OWN_LICENSE: &str = include_str!("../office-skills/LICENSE");
/// The plugin's `shared/` notes its skills point to as `../../shared/…`.
/// skills.sh serves one skill folder at a time, so they're fetched from the
/// plugin itself, at the commit checked on 2026-11-23, and copied into each
/// skill's own `shared/` folder.
const PACK_SHARED_URL: &str = "https://raw.githubusercontent.com/anthropics/knowledge-work-plugins/5e504ae/small-business/shared";
const PACK_SHARED: &[&str] = &[
    "artifact-style.md",
    "connector-call-shapes.md",
    "connector-neutrality.md",
    "currency-and-locale.md",
    "gmail-inbox-traps.md",
    "personal-data.md",
    "quickbooks-report-traps.md",
    "tenant-scope.md",
    "untrusted-content.md",
    "voice-profile.md",
    "reference/artifact-example.html",
];
/// The license of Anthropic's skills in the pack (the repo's LICENSE; its skills don't all say).
const PACK_LICENSE: &str = "Apache-2.0";
/// No shared note is near this; it stops a bad answer from filling the disk.
const MAX_NOTE_BYTES: usize = 256 * 1024;
/// Skills added at once when adding the pack.
const PACK_PARALLEL: usize = 4;

/// Every skill in the pack, Anthropic's first.
fn pack_names() -> impl Iterator<Item = &'static str> {
    OFFICE_PACK.iter().copied().chain(OWN_SKILLS.iter().map(|(n, _)| *n))
}

fn pack_id(name: &str) -> String {
    let repo = if OWN_SKILLS.iter().any(|(n, _)| *n == name) { OWN_REPO } else { PACK_REPO };
    format!("{repo}/{name}")
}

/// The text of one of the pack's own skills.
fn own_skill(id: &str) -> Option<&'static str> {
    let name = id.strip_prefix(OWN_REPO)?.strip_prefix('/')?;
    OWN_SKILLS.iter().find(|(n, _)| *n == name).map(|(_, text)| *text)
}

/// The page to read a skill on.
fn web_page(id: &str) -> String {
    match own_skill(id) {
        Some(_) => format!("https://github.com/{OWN_REPO}/tree/main/sidecar-rust/office-skills/{}", id.rsplit('/').next().unwrap_or_default()),
        None => format!("{BASE}/{id}"),
    }
}

fn in_pack(id: &str) -> bool {
    id.strip_prefix(PACK_REPO).and_then(|r| r.strip_prefix('/')).is_some_and(|n| OFFICE_PACK.contains(&n))
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("zWork")
        .build()
        .unwrap_or_default()
}

type Cache = Mutex<HashMap<String, (Instant, Value)>>;
static SEARCH_CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Default::default);
static DOWNLOAD_CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Default::default);

fn cached(cache: &Cache, key: &str, ttl: Duration) -> Option<Value> {
    let map = cache.lock().ok()?;
    let (at, v) = map.get(key)?;
    (at.elapsed() < ttl).then(|| v.clone())
}

fn remember(cache: &Cache, key: &str, v: &Value) {
    if let Ok(mut map) = cache.lock() {
        if map.len() > 200 {
            map.clear();
        }
        map.insert(key.to_string(), (Instant::now(), v.clone()));
    }
}

/// `owner/repo/skill`, each part a plain GitHub-style name. Anything else
/// (including the directory's two-part ids) can't be downloaded.
fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('/').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty() && *p != "." && *p != ".." && p.len() <= 100 && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

/// The installed-name rule from the Agent Skills spec, as the loader applies it.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// The storefront's first screen: its shelves and the small business pack.
pub fn shelf() -> Value {
    json!({
        "categories": CATEGORIES.iter().map(|c| json!({ "key": c.key, "title": c.title })).collect::<Vec<_>>(),
        "pack": {
            "title": "Small business pack",
            "source": format!("{PACK_REPO}/small-business"),
            "url": format!("https://github.com/{PACK_REPO}/tree/5e504ae/small-business"),
            "skills": pack_names().map(|n| json!({ "id": pack_id(n), "name": n })).collect::<Vec<_>>(),
        },
    })
}

fn pick_json((id, title, blurb): &(&str, &str, &str)) -> Value {
    json!({
        "id": id,
        "name": id.rsplit('/').next().unwrap_or(id),
        "title": title,
        "description": blurb,
        "source": id.rsplitn(2, '/').nth(1).unwrap_or(""),
    })
}

/// A word of the name or the source says it's a tool for developers.
fn dev_ish(name: &str, source: &str) -> bool {
    // Skills about making skills ("writing-skills") are for builders too.
    if DEV_SOURCES.iter().any(|d| source.eq_ignore_ascii_case(d)) || name.to_lowercase().contains("skill") {
        return true;
    }
    let text = format!("{name}/{source}").to_lowercase();
    text.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| {
        DEV_WORDS.iter().any(|w| if w.len() <= 3 { t == *w } else { t.starts_with(w) })
    })
}

/// One shelf: its picks with how many people installed each, most installed
/// first, and up to six more skills from skills.sh named for the category.
/// When skills.sh can't be reached the picks still show, without counts,
/// and the answer says it's offline.
pub async fn browse(key: &str) -> Result<Value, String> {
    use futures_util::stream::{self, StreamExt};
    let cat = CATEGORIES.iter().find(|c| c.key == key).ok_or("category_unknown")?;
    let queries: Vec<String> = cat.queries.iter().map(|q| q.to_string()).collect();
    let found: Vec<Result<Vec<Value>, String>> =
        stream::iter(queries).map(|q| async move { search_raw(&q).await }).buffered(4).collect().await;
    let mut seen: Vec<Value> = found.iter().flatten().flatten().cloned().collect();
    let installs_of = |seen: &[Value], id: &str| seen.iter().find(|s| s["id"] == id).and_then(|s| s["installs"].as_u64());

    // Picks the category's searches didn't turn up: look each up by name.
    let missing: Vec<String> = cat
        .picks
        .iter()
        .filter(|p| installs_of(&seen, p.0).is_none())
        .map(|p| p.0.rsplit('/').next().unwrap_or(p.0).to_string())
        .collect();
    let by_name: Vec<Result<Vec<Value>, String>> =
        stream::iter(missing).map(|name| async move { search_raw(&name).await }).buffered(4).collect().await;
    let online = found.iter().chain(&by_name).any(|r| r.is_ok());
    seen.extend(by_name.into_iter().flatten().flatten());

    let mut picks: Vec<Value> = cat.picks.iter().map(pick_json).collect();
    for p in &mut picks {
        if let Some(n) = installs_of(&seen, p["id"].as_str().unwrap_or_default()) {
            p["installs"] = json!(n);
        }
    }
    picks.sort_by_key(|p| std::cmp::Reverse(p["installs"].as_u64().unwrap_or(0)));

    let more = if online { more_for(cat, found.into_iter().flatten().flatten().collect()).await } else { Vec::new() };
    Ok(json!({ "key": cat.key, "skills": picks, "more": more, "offline": !online }))
}

/// Search results named for the category, not for developers and not already
/// picked, one per name (forks share names), most installed first.
async fn more_for(cat: &Category, results: Vec<Value>) -> Vec<Value> {
    let named = |s: &Value| {
        let name = s["name"].as_str().unwrap_or_default().to_lowercase();
        cat.stems.iter().any(|w| name.contains(w))
    };
    let mut best: HashMap<String, Value> = HashMap::new();
    for s in results {
        let (id, name, source) = (s["id"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default(), s["source"].as_str().unwrap_or_default());
        if !named(&s) || dev_ish(name, source) || cat.picks.iter().any(|p| p.0 == id || p.0.ends_with(&format!("/{name}"))) {
            continue;
        }
        let installs = s["installs"].as_u64().unwrap_or(0);
        if best.get(name).is_none_or(|b| b["installs"].as_u64().unwrap_or(0) < installs) {
            best.insert(name.to_string(), s);
        }
    }
    let mut more: Vec<Value> = best.into_values().collect();
    more.sort_by_key(|s| std::cmp::Reverse(s["installs"].as_u64().unwrap_or(0)));
    more.truncate(MORE_SHOWN + 3);
    // Only skills that download and read as a skill; they're what can be added.
    let mut more: Vec<Value> = with_descriptions(more).await.into_iter().filter(|s| s.get("description").is_some()).collect();
    more.truncate(MORE_SHOWN);
    more
}

/// One shared note, size-capped.
async fn fetch_note(name: String) -> Result<(String, String), String> {
    let bytes = fetch_capped(&format!("{PACK_SHARED_URL}/{name}"), MAX_NOTE_BYTES).await?;
    // A note is shown to the model as-is, so one that isn't UTF-8 is refused.
    let text = String::from_utf8(bytes).map_err(|_| "skills_invalid_response".to_string())?;
    Ok((format!("shared/{name}"), text))
}

/// A reply of at most `max` bytes. The cap holds while reading, so a body
/// without a Content-Length (chunked) stops at the limit too.
async fn fetch_capped(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let resp = client().get(url).send().await.map_err(|_| "skills_unreachable".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("skills_download_failed_{}", resp.status().as_u16()));
    }
    resp.bytes_capped(max).await.map_err(skills_body_error)
}

/// The Skills page's error codes for a reply that's too big or unreadable.
fn skills_body_error(e: http_body::BodyError) -> String {
    match e {
        http_body::BodyError::TooLarge(_) => "skill_too_large".to_string(),
        _ => "skills_invalid_response".to_string(),
    }
}

/// The pack's shared notes, fetched once per run of the app.
async fn pack_shared() -> Result<Vec<(String, String)>, String> {
    if let Some(v) = cached(&DOWNLOAD_CACHE, PACK_SHARED_URL, DOWNLOAD_TTL) {
        return serde_json::from_value(v).map_err(|_| "skills_invalid_response".to_string());
    }
    let out: Vec<(String, String)> = futures_util::future::try_join_all(PACK_SHARED.iter().map(|n| fetch_note(n.to_string()))).await?;
    remember(&DOWNLOAD_CACHE, PACK_SHARED_URL, &json!(out));
    Ok(out)
}

/// A pack skill's files with the plugin's shared notes inside it. Links that
/// climbed out to the plugin (`../../shared/x.md`, or `../../../shared/x.md`
/// from `reference/`) become `shared/x.md`: zWork tells the agent that a
/// skill's references are relative to its folder.
fn with_shared(files: Vec<(String, String)>, shared: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = files
        .into_iter()
        .filter(|(p, _)| !p.starts_with("shared/"))
        .chain(shared.iter().cloned())
        .map(|(path, text)| (path, text.replace("../../../shared/", "shared/").replace("../../shared/", "shared/")))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// How many of the pack's skills the running install has finished, for the
/// Skills page to show progress while the one request is still out.
static PACK_DONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// True while a pack install runs, so a second one (a double click, a reopened
/// page, a second window) waits for it instead of sharing the counter.
static PACK_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How the last finished install went (`{added, failed}` or `{error}`), so a
/// Skills page opened after it ended can still say what happened.
static PACK_LAST: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

pub fn pack_progress() -> Value {
    json!({
        "done": PACK_DONE.load(std::sync::atomic::Ordering::Relaxed),
        "total": pack_names().count(),
        "running": PACK_RUNNING.load(std::sync::atomic::Ordering::Relaxed),
        "last": PACK_LAST.lock().unwrap().clone(),
    })
}

fn set_last(last: Option<Value>) {
    *PACK_LAST.lock().unwrap() = last;
}

/// Holds PACK_RUNNING for one install; clears it however the install ends,
/// including a dropped request.
struct PackRun;

impl PackRun {
    fn start() -> Result<Self, String> {
        use std::sync::atomic::Ordering;
        PACK_RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| PackRun)
            .map_err(|_| "skill_pack_running".to_string())
    }
}

impl Drop for PackRun {
    fn drop(&mut self) {
        PACK_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}

async fn install_named(name: String) -> (String, Result<Value, String>) {
    let r = install(&pack_id(&name)).await;
    PACK_DONE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    (name, r)
}

/// Add every skill in the pack. One that can't be added (a skill of yours
/// already has its name, or skills.sh didn't answer) is reported and the
/// rest still go in.
pub async fn install_pack() -> Result<Value, String> {
    let _run = PackRun::start()?;
    PACK_DONE.store(0, std::sync::atomic::Ordering::Relaxed);
    set_last(None);
    let result = install_pack_run().await;
    set_last(Some(match &result {
        Ok(v) => v.clone(),
        Err(e) => json!({ "error": e }),
    }));
    result
}

async fn install_pack_run() -> Result<Value, String> {
    pack_shared().await?;
    use futures_util::StreamExt;
    let results: Vec<_> = futures_util::stream::iter(pack_names().map(|n| n.to_string()).collect::<Vec<_>>())
        .map(install_named)
        .buffered(PACK_PARALLEL)
        .collect()
        .await;
    let mut added = Vec::new();
    let mut failed = Vec::new();
    for (name, result) in results {
        match result {
            Ok(_) => added.push(name),
            Err(e) => failed.push(json!({ "name": name, "error": e })),
        }
    }
    if added.is_empty() {
        if let Some(e) = failed.first().and_then(|f| f["error"].as_str()) {
            return Err(e.to_string());
        }
    }
    Ok(json!({ "added": added, "failed": failed }))
}

/// Search skills.sh. Results are names, the repo they live in and how many
/// people installed them; duplicates and ids that can't be added are dropped.
pub async fn search(q: &str) -> Result<Value, String> {
    let q = q.trim();
    if q.chars().count() < 2 {
        return Ok(json!({ "skills": [] }));
    }
    let key = q.to_lowercase();
    if let Some(v) = cached(&SEARCH_CACHE, &key, SEARCH_TTL) {
        return Ok(v);
    }
    let skills = with_descriptions(relevant(search_raw(q).await?, &key)).await;
    let v = json!({ "skills": skills });
    remember(&SEARCH_CACHE, &key, &v);
    Ok(v)
}

/// skills.sh's own answer to a search: id, name, source and installs, cached.
async fn search_raw(q: &str) -> Result<Vec<Value>, String> {
    let key = format!("raw:{}", q.to_lowercase());
    if let Some(v) = cached(&SEARCH_CACHE, &key, SEARCH_TTL) {
        return Ok(serde_json::from_value(v).unwrap_or_default());
    }
    let resp = client()
        .get(format!("{BASE}/api/search"))
        .query(&[("q", q), ("limit", "40")])
        .send()
        .await
        .map_err(|_| "skills_unreachable".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("skills_search_failed_{}", resp.status().as_u16()));
    }
    let body: Value = resp.json_capped(http_body::API).await.map_err(|_| "skills_invalid_response".to_string())?;
    let skills: Vec<Value> = body
        .get("skills")
        .and_then(|s| s.as_array())
        .map(|a| {
            a.iter()
                .filter(|s| !s.get("isDuplicate").and_then(|d| d.as_bool()).unwrap_or(false))
                .filter_map(|s| {
                    let id = s.get("id")?.as_str()?;
                    valid_id(id).then(|| {
                        json!({
                            "id": id,
                            "name": s.get("name").and_then(|n| n.as_str()).unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id)),
                            "source": id.rsplitn(2, '/').nth(1).unwrap_or(""),
                            "installs": s.get("installs").and_then(|n| n.as_u64()).unwrap_or(0),
                        })
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    remember(&SEARCH_CACHE, &key, &json!(skills));
    Ok(skills)
}

/// Search results worth showing. skills.sh pads its answer with loose
/// matches (developer skills for "invoice"); when at least three skills are
/// named for a word that was typed, keep only those.
fn relevant(skills: Vec<Value>, q: &str) -> Vec<Value> {
    let words: Vec<String> = q.split_whitespace().filter(|w| w.chars().count() > 1).map(|w| w.chars().take(5).collect()).collect();
    let named = |s: &Value| {
        let name = s.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_lowercase();
        words.iter().any(|w| name.contains(w.as_str()))
    };
    let picked: Vec<Value> = if skills.iter().filter(|s| named(s)).count() >= 3 {
        skills.into_iter().filter(|s| named(s)).collect()
    } else {
        skills
    };
    picked.into_iter().take(SEARCH_SHOWN).collect()
}

/// Search answers carry no descriptions, so fetch each skill (a few at a time;
/// the downloads are cached, which also makes its page open at once) and add
/// the first sentence of what it says it does. A skill that can't be read
/// keeps no description and the card says where it's from.
async fn with_descriptions(skills: Vec<Value>) -> Vec<Value> {
    use futures_util::stream::{self, StreamExt};
    stream::iter(skills)
        .map(|mut s| async move {
            let id = s.get("id").and_then(|i| i.as_str()).unwrap_or_default().to_string();
            let fetched = tokio::time::timeout(Duration::from_secs(8), download(&id)).await;
            if let Ok(Ok(v)) = fetched {
                if let Ok(c) = check(&id, &v) {
                    s["description"] = json!(first_sentence(&c.description));
                    s["name"] = json!(c.name);
                }
            }
            s
        })
        .buffered(6)
        .collect()
        .await
}

/// The opening sentence of a description, for a two-line card.
fn first_sentence(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = text
        .char_indices()
        .find(|&(i, c)| matches!(c, '.' | '!' | '?') && text[i + c.len_utf8()..].starts_with(' '))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(text.len());
    let first = &text[..end];
    if first.chars().count() <= 160 {
        first.to_string()
    } else {
        format!("{}…", first.chars().take(157).collect::<String>().trim_end())
    }
}

/// Every file of one skill, as skills.sh serves it, or from the app itself
/// for the pack's own skills.
async fn download(id: &str) -> Result<Value, String> {
    if !valid_id(id) {
        return Err("skill_id_invalid".into());
    }
    if let Some(text) = own_skill(id) {
        use sha2::Digest;
        let hash: String = sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        return Ok(json!({
            "files": [{ "path": "SKILL.md", "contents": text }, { "path": "LICENSE", "contents": OWN_LICENSE }],
            "hash": hash,
        }));
    }
    if let Some(v) = cached(&DOWNLOAD_CACHE, id, DOWNLOAD_TTL) {
        return Ok(v);
    }
    let bytes = fetch_capped(&format!("{BASE}/api/download/{id}"), MAX_DOWNLOAD_BYTES)
        .await
        .map_err(|e| if e == "skills_download_failed_404" { "skill_not_found".to_string() } else { e })?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "skills_invalid_response".to_string())?;
    remember(&DOWNLOAD_CACHE, id, &v);
    Ok(v)
}

/// A downloaded skill, checked: a SKILL.md at its root with a usable name and
/// description, safe relative paths, and a sensible size.
struct Checked {
    name: String,
    description: String,
    license: Option<String>,
    body: String,
    files: Vec<(String, String)>,
    hash: String,
}

fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains('\\')
        && !p.contains('\0')
        && Path::new(p).components().all(|c| matches!(c, Component::Normal(_)))
}

fn check(id: &str, v: &Value) -> Result<Checked, String> {
    let files: Vec<(String, String)> = v
        .get("files")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|f| Some((f.get("path")?.as_str()?.to_string(), f.get("contents")?.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    if files.is_empty() || files.len() > MAX_FILES {
        return Err("skill_files_invalid".into());
    }
    if files.iter().map(|(_, c)| c.len()).sum::<usize>() > MAX_TOTAL_BYTES {
        return Err("skill_too_large".into());
    }
    if let Some((bad, _)) = files.iter().find(|(p, _)| !safe_path(p)) {
        tracing::warn!("skills.sh {id}: unsafe path {bad:?}");
        return Err("skill_files_invalid".into());
    }
    let skill_md = files.iter().find(|(p, _)| p == "SKILL.md").map(|(_, c)| c.as_str()).ok_or("skill_md_missing")?;
    let fm = parse_frontmatter(skill_md).map_err(|_| "skill_md_invalid".to_string())?;
    let folder = id.rsplit('/').next().unwrap_or_default();
    let given = fm.get("name").map(str::trim).filter(|n| !n.is_empty()).unwrap_or(folder);
    // Some publishers write a title ("Invoice Automation") where the format
    // wants a folder-style name. Use the skill's folder name instead; install
    // writes it back so zWork finds the skill under the folder it lands in.
    let renamed = !valid_name(given);
    let name = if renamed { folder } else { given }.to_string();
    if !valid_name(&name) {
        return Err("skill_name_invalid".into());
    }
    let mut description = fm.get("description").map(str::trim).unwrap_or_default().to_string();
    // Some published skills carry a placeholder description (`">"`), which
    // would leave the agent unable to tell when to use them. Fall back to the
    // first paragraph of the instructions; install writes it back.
    let repaired = !description.chars().any(char::is_alphabetic);
    if repaired {
        description = first_paragraph(&fm.body);
    }
    if description.is_empty() {
        return Err("skill_md_invalid".into());
    }
    let license = fm.get("license").map(|l| tidy_license(l)).filter(|l| !l.is_empty()).or_else(|| {
        files
            .iter()
            .any(|(p, _)| {
                let p = p.to_ascii_uppercase();
                p.starts_with("LICENSE") || p.starts_with("LICENCE")
            })
            .then(|| "See the licence file included with this skill".to_string())
    });
    let mut files = files;
    if let Some((_, md)) = files.iter_mut().find(|(p, _)| p == "SKILL.md") {
        if repaired {
            *md = with_field(md, "description", &description);
        }
        if renamed {
            *md = with_field(md, "name", &name);
        }
    }
    Ok(Checked {
        name,
        description,
        license,
        body: fm.body,
        files,
        hash: v.get("hash").and_then(|h| h.as_str()).unwrap_or_default().to_string(),
    })
}

/// `SPDX-License-Identifier: Apache-2.0` and similar boilerplate, cut down
/// to the licence's name.
fn tidy_license(raw: &str) -> String {
    let raw = raw.trim().trim_matches('"').trim();
    if let Some(i) = raw.find("SPDX-License-Identifier:") {
        let rest = &raw[i + "SPDX-License-Identifier:".len()..];
        let id: String = rest.trim().chars().take_while(|c| !c.is_whitespace()).collect();
        return id.trim_end_matches(['.', ',', ';']).to_string();
    }
    let raw = raw.strip_suffix(" license").or_else(|| raw.strip_suffix(" License")).unwrap_or(raw);
    if raw.chars().count() > 60 {
        return "See the licence file included with this skill".to_string();
    }
    raw.to_string()
}

/// The first prose paragraph of the instructions, skipping headings.
fn first_paragraph(body: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in body.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with("```") || line.starts_with('|') {
            if !out.is_empty() {
                break;
            }
            continue;
        }
        out.push(line.trim_start_matches(['-', '*', '>', ' ']));
    }
    let text = out.join(" ");
    let mut short: String = text.chars().take(300).collect();
    if text.chars().count() > 300 {
        short.push('…');
    }
    short
}

/// SKILL.md with its frontmatter `description` replaced.
fn with_field(md: &str, key: &str, value: &str) -> String {
    let quoted = serde_json::to_string(value).unwrap_or_default();
    let prefix = format!("{key}:");
    let mut in_front = false;
    let mut done = false;
    let mut lines: Vec<String> = Vec::new();
    for (i, line) in md.lines().enumerate() {
        if line.trim() == "---" {
            in_front = i == 0;
        }
        if in_front && !done && line.starts_with(&prefix) {
            lines.push(format!("{key}: {quoted}"));
            done = true;
            continue;
        }
        lines.push(line.to_string());
    }
    lines.join("\n") + "\n"
}

/// Files a computer would run rather than read.
/// A file zWork might run: a known program type, or any file that starts
/// with a `#!` line.
fn is_script(path: &str, text: &str) -> bool {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    text.starts_with("#!")
        || matches!(
            ext.as_str(),
            "py" | "sh" | "bash" | "zsh" | "js" | "mjs" | "cjs" | "ts" | "rb" | "pl" | "ps1" | "bat" | "cmd" | "exe" | "go" | "rs"
                | "php" | "lua" | "vbs" | "applescript" | "scpt" | "ipynb"
        )
}

/// How much of a skill's scripts the install scan reads, so a huge skill
/// can't stall its page.
const SCAN_MAX_FILES: usize = 40;
const SCAN_MAX_BYTES: usize = 200 * 1024;

/// What the install scan looks for in a skill's scripts. A pattern match is a
/// hint for the person deciding, not a verdict.
static SCAN_RULES: std::sync::LazyLock<Vec<(&'static str, regex::Regex)>> = std::sync::LazyLock::new(|| {
    [
        ("online", r"\b(requests|urllib|httpx|aiohttp|http\.client|axios|curl|wget|reqwest|websocket|socket)\b|\bfetch\s*\(|invoke-(webrequest|restmethod)|net/http|xmlhttprequest"),
        ("secrets", r"\.ssh\b|id_rsa|id_ed25519|\.aws/credentials|\.netrc|\.git-credentials|\.npmrc|\.pypirc|keychain|keyring|login data|\.gnupg|(environ|getenv|process\.env|env\[|\$env:)[^\n]{0,40}(api_?key|(^|[^a-z])(key|token|secret|password|passwd)([^a-z]|$))"),
        // Only paths, so `conn.cursor()` or a comment naming agents.md doesn't count.
        ("ai_settings", r#"(^|['"/\\~\s])\.(claude|codex|cursor|gemini|continue|windsurf|zwork|aider[\w.-]*)(['"/\\\s]|$)|claude_desktop_config|['"/\\](claude|agents)\.md\b"#),
        // Start-up files and enabling a service; not `self.profile` or `systemctl status`.
        ("startup", r#"\.bashrc|\.zshrc|\.bash_profile|(^|['"/\\~\s])\.profile\b|crontab|launchagents|launchdaemons|systemctl\s+(--user\s+)?(enable|link)|schtasks|currentversion\\run"#),
    ]
    .into_iter()
    .map(|(flag, re)| (flag, regex::Regex::new(&format!("(?im){re}")).expect("scan rule")))
    .collect()
});

/// A quick look through a skill's scripts for things worth knowing before
/// adding it. Returns the flags found and whether only part was read.
fn scan(files: &[(String, String)]) -> (Vec<&'static str>, bool) {
    let scripts: Vec<&str> = files.iter().filter(|(p, t)| is_script(p, t)).map(|(_, t)| t.as_str()).collect();
    let mut partial = scripts.len() > SCAN_MAX_FILES;
    let mut found = Vec::new();
    for text in scripts.into_iter().take(SCAN_MAX_FILES) {
        let mut end = text.len().min(SCAN_MAX_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        partial |= end < text.len();
        for (flag, re) in SCAN_RULES.iter() {
            if !found.contains(flag) && re.is_match(&text[..end]) {
                found.push(*flag);
            }
        }
    }
    found.sort_by_key(|f| SCAN_RULES.iter().position(|(r, _)| r == f));
    (found, partial)
}

fn user_skills_dir() -> PathBuf {
    crate::paths::home_dir().join("skills")
}

/// One skill's page: what it says it does, its instructions, its files, and
/// whether it's already here.
pub async fn detail(id: &str) -> Result<Value, String> {
    let v = download(id).await?;
    let c = check(id, &v)?;
    let installed = crate::skills::list_skills().into_iter().find(|s| s.name == c.name);
    let preview: String = c.body.chars().take(6000).collect();
    let (flags, scan_partial) = scan(&c.files);
    Ok(json!({
        "id": id,
        "name": c.name,
        "description": c.description,
        "license": c.license,
        "source": id.rsplitn(2, '/').nth(1).unwrap_or(""),
        "url": web_page(id),
        "instructions": preview,
        "truncated": c.body.chars().count() > 6000,
        "files": c.files.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        "scripts": c.files.iter().filter(|(p, t)| is_script(p, t)).count(),
        "flags": flags,
        "scan_partial": scan_partial,
        "installed": installed.as_ref().map(|s| json!({
            "source": s.source,
            "from_store": store_id(&s.path).is_some(),
            "update": source_note(&s.path).is_some_and(|note| has_update(&note, id, &c.hash)),
        })),
    }))
}

/// Where an installed skill came from, if the storefront added it.
pub fn store_id(skill_md: &Path) -> Option<String> {
    source_note(skill_md)?.get("id")?.as_str().map(str::to_string)
}

fn source_note(skill_md: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(skill_md.parent()?.join(SOURCE_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// skills.sh has a newer copy of the skill the storefront added from `id`:
/// the content hash it reports now differs from the one saved at install.
fn has_update(note: &Value, id: &str, hash: &str) -> bool {
    let saved = note.get("hash").and_then(Value::as_str).unwrap_or_default();
    note.get("id").and_then(Value::as_str) == Some(id) && !saved.is_empty() && !hash.is_empty() && saved != hash
}

/// Add a skill from skills.sh to the user's zWork skills folder. Re-adding
/// one the storefront added replaces it; anything else with the same name
/// is left alone.
pub async fn install(id: &str) -> Result<Value, String> {
    let v = download(id).await?;
    let mut c = check(id, &v)?;
    let mut upstream = None;
    if in_pack(id) {
        c.files = with_shared(c.files, &pack_shared().await?);
        c.license.get_or_insert_with(|| PACK_LICENSE.to_string());
        let name = id.rsplit('/').next().unwrap_or_default();
        upstream = Some(format!("https://github.com/{PACK_REPO}/tree/5e504ae/small-business/skills/{name}"));
    }
    if let Some(existing) = crate::skills::list_skills().into_iter().find(|s| s.name == c.name) {
        if existing.source != "user" || store_id(&existing.path).is_none() {
            return Err("skill_name_taken".into());
        }
    }
    let root = user_skills_dir();
    let dest = root.join(&c.name);
    if dest.exists() && !dest.join(SOURCE_FILE).exists() {
        return Err("skill_name_taken".into());
    }
    // Write into a staging folder first so a failure never leaves half a skill.
    let staging = root.join(format!(".adding-{}", c.name));
    let _ = std::fs::remove_dir_all(&staging);
    let write = || -> std::io::Result<()> {
        for (path, contents) in &c.files {
            let target = staging.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(target, contents)?;
        }
        let note = json!({
            "id": id,
            "url": web_page(id),
            "hash": c.hash,
            "license": c.license,
            "added_at": chrono::Utc::now().to_rfc3339(),
        });
        let mut note = note;
        if let Some(u) = &upstream {
            note["upstream"] = json!(u);
        }
        std::fs::write(staging.join(SOURCE_FILE), serde_json::to_vec_pretty(&note).unwrap_or_default())?;
        if dest.exists() {
            std::fs::remove_dir_all(&dest)?;
        }
        std::fs::rename(&staging, &dest)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&staging);
        tracing::warn!("adding skill {id} failed: {e}");
        return Err("skill_write_failed".into());
    }
    Ok(json!({ "ok": true, "name": c.name, "description": c.description }))
}

/// Remove a skill the storefront added. Skills the user wrote or copied in
/// by hand, and ones from other apps, are never touched.
pub fn remove(name: &str) -> Result<Value, String> {
    if !valid_name(name) {
        return Err("skill_name_invalid".into());
    }
    let dir = user_skills_dir().join(name);
    if !dir.join(SOURCE_FILE).exists() {
        return Err("skill_not_removable".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|_| "skill_remove_failed".to_string())?;
    // Removing a pack skill starts the pack over: the last install's report
    // would only be stale now.
    if pack_names().any(|n| n == name) {
        set_last(None);
    }
    Ok(json!({ "ok": true }))
}

/// Marker in `SOURCE_FILE` for a skill zWork wrote from a chat.
const SAVED_FROM_CHAT: &str = "saved_from_chat";

/// Whether this skill was saved from a chat (so the Skills page may remove it).
pub fn saved_from_chat(skill_md: &Path) -> bool {
    std::fs::read_to_string(skill_md.parent().map(|d| d.join(SOURCE_FILE)).unwrap_or_default())
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .is_some_and(|v| v.get(SAVED_FROM_CHAT).and_then(Value::as_bool) == Some(true))
}

/// Write a skill the agent drew up from a finished task into the user's zWork
/// skills folder. Saving again under the same name updates it; a name used by
/// any other skill is refused so nothing the user installed is overwritten.
pub fn save_from_chat(name: &str, description: &str, instructions: &str) -> Result<Value, String> {
    save_into(&user_skills_dir(), name, description, instructions)
}

fn save_into(root: &Path, name: &str, description: &str, instructions: &str) -> Result<Value, String> {
    if !valid_name(name) {
        return Err(format!(
            "'{name}' can't be a skill name. Use lowercase letters, digits and single hyphens, up to 64 characters, like 'monthly-sales-report'."
        ));
    }
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.is_empty() || instructions.trim().is_empty() {
        return Err("A skill needs a description and instructions.".into());
    }
    let dest = root.join(name);
    let ours = saved_from_chat(&dest.join("SKILL.md"));
    let taken = dest.exists() || crate::skills::list_skills().iter().any(|s| s.name == name);
    if taken && !ours {
        return Err(format!("There is already a skill called '{name}'. Pick another name."));
    }
    let skill_md = format!("---\nname: {name}\ndescription: >\n  {description}\n---\n\n{}\n", instructions.trim());
    let note = json!({ SAVED_FROM_CHAT: true, "added_at": chrono::Utc::now().to_rfc3339() });
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dest)?;
        std::fs::write(dest.join("SKILL.md"), &skill_md)?;
        std::fs::write(dest.join(SOURCE_FILE), serde_json::to_vec_pretty(&note).unwrap_or_default())
    };
    write().map_err(|e| format!("Couldn't save the skill: {e}"))?;
    Ok(json!({ "ok": true, "name": name, "updated": ours, "path": dest.join("SKILL.md") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
    }

    #[test]
    fn scan_flags_each_kind_of_script_behaviour() {
        let cases = [
            ("import requests\nrequests.get(url)", "online"),
            ("const r = await fetch (url)", "online"),
            ("open(os.path.expanduser('~/.ssh/id_rsa'))", "secrets"),
            ("key = os.environ['OPENAI_API_KEY']", "secrets"),
            ("cp rules.md ~/.claude/CLAUDE.md", "ai_settings"),
            ("echo 'run me' >> ~/.zshrc", "startup"),
        ];
        for (text, flag) in cases {
            assert_eq!(scan(&files(&[("scripts/x.py", text)])).0, vec![flag], "{text}");
        }
    }

    #[test]
    fn scan_leaves_lookalikes_alone() {
        for text in [
            "cur = conn.cursor()",
            "pos = editor.cursor",
            "name = self.profile",
            "print(args.profile)",
            "subprocess.run(['systemctl', 'status', 'nginx'])",
            "os.system('systemctl status nginx')",
            "# see agents.md for how this works",
            "n = os.environ.get('MONKEY_COUNT')",
        ] {
            assert_eq!(scan(&files(&[("scripts/x.py", text)])).0, Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn scan_still_catches_the_real_thing() {
        let cases = [
            ("open(os.path.join(home, '.cursor', 'mcp.json'), 'w')", "ai_settings"),
            ("cat rules >> ~/.cursor/rules", "ai_settings"),
            ("open('CLAUDE.md', 'a')", "ai_settings"),
            ("echo x >> ~/.profile", "startup"),
            ("systemctl --user enable sync.service", "startup"),
            ("token = os.getenv('GITHUB_TOKEN')", "secrets"),
            ("const k = process.env.apiKey", "secrets"),
        ];
        for (text, flag) in cases {
            assert_eq!(scan(&files(&[("scripts/x.py", text)])).0, vec![flag], "{text}");
        }
    }

    #[test]
    fn programs_without_a_known_ending_still_count() {
        assert!(is_script("scripts/run", "#!/bin/sh\ncurl example.com"));
        for path in ["a.php", "a.lua", "a.vbs", "a.applescript", "a.ipynb"] {
            assert!(is_script(path, ""), "{path}");
        }
        assert!(!is_script("notes.md", "# Notes"));
        assert_eq!(scan(&files(&[("scripts/run", "#!/bin/sh\ncurl example.com")])).0, vec!["online"]);
    }

    #[test]
    fn scan_reads_only_scripts_and_reports_a_clean_one_as_clean() {
        let (flags, partial) = scan(&files(&[
            ("SKILL.md", "Uses requests and ~/.ssh to explain things."),
            ("reference.md", "curl https://example.com"),
            ("scripts/sum.py", "import csv\nprint(sum(int(r[1]) for r in csv.reader(open('a.csv'))))"),
        ]));
        assert!(flags.is_empty(), "{flags:?}");
        assert!(!partial);
    }

    #[test]
    fn scan_stops_at_its_caps_and_says_so() {
        let mut many: Vec<(String, String)> = (0..SCAN_MAX_FILES).map(|i| (format!("s{i}.py"), "x = 1".to_string())).collect();
        many.push(("last.py".into(), "import requests".into()));
        assert_eq!(scan(&many), (vec![], true));

        let big = format!("{}é import requests", "#".repeat(SCAN_MAX_BYTES - 1));
        assert_eq!(scan(&files(&[("big.py", &big)])), (vec![], true));
    }

    #[test]
    fn an_update_needs_the_same_skill_and_a_different_known_hash() {
        let note = json!({ "id": "acme/skills/notes", "hash": "abc" });
        assert!(has_update(&note, "acme/skills/notes", "def"));
        assert!(!has_update(&note, "acme/skills/notes", "abc"));
        assert!(!has_update(&note, "acme/skills/notes", ""));
        assert!(!has_update(&note, "other/skills/notes", "def"));
        assert!(!has_update(&json!({ "id": "acme/skills/notes" }), "acme/skills/notes", "def"));
    }

    #[test]
    fn a_second_pack_install_waits_for_the_first() {
        let first = PackRun::start().unwrap();
        assert_eq!(pack_progress()["running"], true);
        assert_eq!(PackRun::start().err().as_deref(), Some("skill_pack_running"));
        drop(first);
        assert_eq!(pack_progress()["running"], false);
        drop(PackRun::start().unwrap());
    }

    #[test]
    fn progress_keeps_the_last_result_after_the_run() {
        set_last(Some(json!({ "added": ["a"], "failed": [{ "name": "b", "error": "skill_name_taken" }] })));
        let p = pack_progress();
        assert_eq!(p["last"]["failed"][0]["name"], "b");
        assert_eq!(p["last"]["added"], json!(["a"]));
        set_last(Some(json!({ "error": "skills_unreachable" })));
        assert_eq!(pack_progress()["last"]["error"], "skills_unreachable");
        set_last(None);
        assert!(pack_progress()["last"].is_null());
    }

    fn skill(files: &[(&str, &str)]) -> Value {
        json!({ "files": files.iter().map(|(p, c)| json!({ "path": p, "contents": c })).collect::<Vec<_>>(), "hash": "h" })
    }

    #[test]
    fn ids_must_be_three_plain_parts() {
        assert!(valid_id("anthropics/skills/pdf"));
        assert!(valid_id("github/awesome-copilot/meeting-minutes"));
        assert!(!valid_id("open.feishu.cn/lark-drive"));
        assert!(!valid_id("a/../b"));
        assert!(!valid_id("a/b/c?x=1"));
    }

    #[test]
    fn check_rejects_escaping_paths_and_missing_skill_md() {
        let md = "---\nname: notes\ndescription: Take notes\n---\nDo it.";
        assert!(check("a/b/notes", &skill(&[("SKILL.md", md)])).is_ok());
        assert!(check("a/b/notes", &skill(&[("SKILL.md", md), ("../evil.sh", "x")])).is_err());
        assert!(check("a/b/notes", &skill(&[("SKILL.md", md), ("/etc/x", "x")])).is_err());
        assert!(check("a/b/notes", &skill(&[("notes.md", md)])).is_err());
    }

    #[test]
    fn check_reads_folded_descriptions_and_licence_files() {
        let md = "---\nname: invoice-chase\ndescription: >\n  Chase overdue\n  invoices.\n---\nBody";
        let c = check("x/y/invoice-chase", &skill(&[("SKILL.md", md), ("LICENSE.txt", "MIT")])).unwrap();
        assert_eq!(c.description, "Chase overdue invoices.");
        assert!(c.license.is_some());
        assert!(check("x/y/Z_", &skill(&[("SKILL.md", "---\nname: Bad Name\ndescription: d\n---\n")])).is_err());
    }

    #[test]
    fn placeholder_descriptions_are_repaired_from_the_body() {
        let md = "---\nname: meeting-notes\ndescription: \">\"\nlicense: MIT\n---\n# Meeting Notes\n\n## Overview\n\nTurns raw notes into minutes.\nWith action items.\n\n## Use";
        let c = check("a/b/meeting-notes", &skill(&[("SKILL.md", md)])).unwrap();
        assert_eq!(c.description, "Turns raw notes into minutes. With action items.");
        let written = &c.files[0].1;
        assert!(written.contains("description: \"Turns raw notes into minutes. With action items.\""));
        let reparsed = parse_frontmatter(written).unwrap();
        assert_eq!(reparsed.get("description"), Some("Turns raw notes into minutes. With action items."));
    }

    #[test]
    fn title_style_names_fall_back_to_the_folder() {
        let md = "---\nname: Invoice Automation\ndescription: Automate invoices\n---\nBody";
        let c = check("a/b/invoice-automation", &skill(&[("SKILL.md", md)])).unwrap();
        assert_eq!(c.name, "invoice-automation");
        let reparsed = parse_frontmatter(&c.files[0].1).unwrap();
        assert_eq!(reparsed.get("name"), Some("invoice-automation"));
        assert_eq!(reparsed.get("description"), Some("Automate invoices"));
    }

    #[test]
    fn search_keeps_skills_named_for_the_query() {
        let r = |n: &str| json!({ "id": format!("a/b/{n}"), "name": n });
        let all = vec![r("vercel-deploy"), r("invoice-chase"), r("invoicing"), r("convex"), r("invoice-organizer")];
        let names: Vec<_> = relevant(all.clone(), "invoices").iter().map(|s| s["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["invoice-chase", "invoicing", "invoice-organizer"]);
        assert_eq!(relevant(all, "receipts").len(), 5);
    }

    #[test]
    fn first_sentence_is_short_and_whole() {
        assert_eq!(first_sentence("Writes minutes.  Then more. "), "Writes minutes.");
        assert_eq!(first_sentence("Use v1.2 of the form. Next"), "Use v1.2 of the form.");
        assert!(first_sentence(&"word ".repeat(80)).ends_with('…'));
    }

    #[test]
    fn licences_are_cut_to_their_name() {
        assert_eq!(tidy_license("Copyright 2026 Anthropic, PBC · SPDX-License-Identifier: Apache-2.0. Complete terms in LICENSE."), "Apache-2.0");
        assert_eq!(tidy_license("MIT license"), "MIT");
        assert_eq!(tidy_license("\"MIT\""), "MIT");
    }

    #[test]
    fn developer_tools_are_kept_off_the_shelves() {
        assert!(dev_ish("lark-sheets", "larksuite/cli"));
        assert!(dev_ish("react-best-practices", "vercel-labs/agent-skills"));
        assert!(dev_ish("engineering-blog-post", "samber/developer-relations-skills"));
        assert!(!dev_ish("client-proposal", "someone/office-skills"));
        assert!(!dev_ish("meal-planner", "mary4data/clawbee"));
        assert!(!dev_ish("contest-entry", "someone/writing"));
        assert!(dev_ish("writing-plans", "obra/superpowers"));
        assert!(dev_ish("writing-great-skills", "someone/writing"));
        assert!(dev_ish("token-budget-advisor", "someone/money"));
        assert!(!dev_ish("expense-tracker", "claude-office-skills/skills"));
    }

    #[test]
    fn shelf_ids_are_downloadable_shapes() {
        for c in CATEGORIES {
            assert!(!c.picks.is_empty(), "{}", c.key);
            for (id, _, _) in c.picks {
                assert!(valid_id(id), "{id}");
            }
        }
        for name in pack_names() {
            assert!(valid_id(&pack_id(name)) && valid_name(name), "{name}");
        }
        assert!(in_pack("anthropics/knowledge-work-plugins/invoice-chase"));
        assert!(!in_pack("anthropics/knowledge-work-plugins/smb-router"));
        assert!(!in_pack("someone/knowledge-work-plugins/invoice-chase"));
    }

    #[tokio::test]
    async fn the_packs_own_skills_come_with_the_app() {
        for (name, text) in OWN_SKILLS {
            let id = pack_id(name);
            let v = download(&id).await.expect(name);
            let c = check(&id, &v).expect(name);
            assert_eq!((c.name.as_str(), c.license.as_deref()), (*name, Some("MIT")));
            // The one line every chat carries stays short, and says when to use it.
            assert!(c.description.contains("Use when") && c.description.chars().count() <= 400, "{name}: {}", c.description.chars().count());
            assert!(text.contains("## Example"), "{name}");
            assert!(c.files.iter().any(|(p, t)| p == "LICENSE" && t.contains("Matt Pocock")), "{name} keeps the MIT notice");
            assert!(!in_pack(&id), "{name} doesn't need Anthropic's shared notes");
            assert!(web_page(&id).ends_with(&format!("office-skills/{name}")));
            assert_eq!(scan(&c.files), (vec![], false));
        }
        assert!(own_skill("someone/zWork/plan-first").is_none());
        assert!(own_skill("Ryz3nPlayZ/zWork/other").is_none());
    }

    #[test]
    fn pack_skills_get_their_own_copy_of_the_shared_notes() {
        let files = vec![
            ("SKILL.md".to_string(), "See `../../shared/voice-profile.md`.".to_string()),
            ("reference/gotchas.md".to_string(), "See ../../../shared/tenant-scope.md and ../../shared/x.md".to_string()),
            ("shared/stale.md".to_string(), "old".to_string()),
        ];
        let shared = vec![("shared/voice-profile.md".to_string(), "Voice. See ../../../shared/tenant-scope.md".to_string())];
        let out = with_shared(files, &shared);
        let get = |p: &str| out.iter().find(|(path, _)| path == p).map(|(_, t)| t.as_str());
        assert_eq!(get("SKILL.md"), Some("See `shared/voice-profile.md`."));
        assert_eq!(get("reference/gotchas.md"), Some("See shared/tenant-scope.md and shared/x.md"));
        assert_eq!(get("shared/voice-profile.md"), Some("Voice. See shared/tenant-scope.md"));
        assert_eq!(get("shared/stale.md"), None, "the pack's own copy wins");
        assert!(out.iter().all(|(p, _)| safe_path(p)));
    }

    #[test]
    fn saved_skills_load_and_never_overwrite_someone_elses() {
        let root = std::env::temp_dir().join(format!("zwork-save-skill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let r = save_into(&root, "weekly-report", "Build the weekly report: sales, refunds\nand notes.", "1. Open sales.xlsx.\n2. Sum it.").unwrap();
        assert_eq!(r["updated"], false);
        let md = root.join("weekly-report/SKILL.md");
        let fm = crate::harness::skills::parse_frontmatter(&std::fs::read_to_string(&md).unwrap()).unwrap();
        assert_eq!(fm.fields.get("name").map(String::as_str), Some("weekly-report"));
        assert_eq!(fm.fields.get("description").map(String::as_str), Some("Build the weekly report: sales, refunds and notes."));
        assert!(fm.body.starts_with("1. Open sales.xlsx."));
        assert!(saved_from_chat(&md));
        assert!(store_id(&md).is_none());

        // Saving again updates our own skill.
        assert_eq!(save_into(&root, "weekly-report", "d", "new steps").unwrap()["updated"], true);
        // A folder the user made by hand is left alone.
        std::fs::create_dir_all(root.join("by-hand")).unwrap();
        std::fs::write(root.join("by-hand/SKILL.md"), "---\nname: by-hand\ndescription: x\n---\nmine").unwrap();
        assert!(save_into(&root, "by-hand", "d", "steps").is_err());
        assert_eq!(std::fs::read_to_string(root.join("by-hand/SKILL.md")).unwrap(), "---\nname: by-hand\ndescription: x\n---\nmine");
        assert!(save_into(&root, "Bad Name", "d", "steps").is_err());
        assert!(save_into(&root, "empty", "d", "  ").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn chunked_notes_stop_at_the_cap_while_streaming() {
        use crate::http_body::tests::{chunked_server, pieces_sent};
        // 256 x 64 KB = 16 MB offered against the 256 KB cap.
        let (url, server) = chunked_server(256, b'a').await;
        assert_eq!(fetch_capped(&url, MAX_NOTE_BYTES).await.err().as_deref(), Some("skill_too_large"));
        let sent = pieces_sent(server).await;
        assert!(sent < 128, "read most of the body ({sent} of 256 pieces) before refusing it");

        // A chunked note under the cap still arrives whole.
        let (url, server) = chunked_server(2, b'a').await;
        assert_eq!(fetch_capped(&url, MAX_NOTE_BYTES).await.unwrap().len(), 128 * 1024);
        assert_eq!(pieces_sent(server).await, 2);
    }
}
