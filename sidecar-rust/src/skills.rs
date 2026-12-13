//! Skills from everywhere people keep them, loaded by the harness's Agent
//! Skills loader ([`crate::harness::skills`]).
//!
//! A skill installed for Claude Code, Codex, opencode or pi works in zWork
//! unchanged. When two locations define the same name the first wins:
//! the user's zWork skills, then the working directory's, then the skills
//! bundled with the app (written for zWork's tools), then other agents'
//! global folders.

use std::path::{Path, PathBuf};

use crate::harness::skills::{format_skill_invocation, load_skills, parse_frontmatter, LoadSkillsOptions, Skill};

#[derive(Clone, Debug)]
pub struct SkillMeta {
    /// What `read_skill` takes: the skill's name.
    pub slug: String,
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    /// "user" | "project" | "claude" | "codex" | ... | "bundled"
    pub source: String,
}

/// Project-local skill folders, relative to the working directory.
const PROJECT_DIRS: &[&str] = &[".zwork/skills", ".claude/skills", ".agents/skills", ".pi/skills", ".opencode/skill", ".opencode/skills"];

/// Other agents' global skill folders, relative to the home directory.
const GLOBAL_DIRS: &[(&str, &str)] = &[
    (".claude/skills", "claude"),
    (".agents/skills", "agents"),
    (".pi/agent/skills", "pi"),
    (".config/opencode/skill", "opencode"),
    (".config/opencode/skills", "opencode"),
    (".codex/skills", "codex"),
];

fn locations(cwd: &Path, home: &Path) -> Vec<(PathBuf, String)> {
    let mut out = vec![(crate::paths::home_dir().join("skills"), "user".to_string())];
    out.extend(PROJECT_DIRS.iter().map(|d| (cwd.join(d), "project".to_string())));
    out.push((crate::paths::skills_dir(), "bundled".to_string()));
    out.extend(GLOBAL_DIRS.iter().map(|(d, src)| (home.join(d), src.to_string())));
    out
}

fn load_all() -> Vec<Skill> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let home = dirs::home_dir().unwrap_or_default();
    let mut skills = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (dir, source) in locations(&cwd, &home) {
        if !dir.is_dir() {
            continue;
        }
        let loaded = load_skills(&LoadSkillsOptions {
            cwd: cwd.clone(),
            agent_dir: PathBuf::new(),
            skill_paths: vec![dir],
            include_defaults: false,
        });
        for mut s in loaded.skills {
            if seen.insert(s.name.to_lowercase()) {
                s.source = source.clone();
                skills.push(s);
            }
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

pub fn list_skills() -> Vec<SkillMeta> {
    load_all()
        .into_iter()
        .filter(|s| !s.disable_model_invocation)
        .map(|s| SkillMeta {
            slug: s.name.clone(),
            name: s.name,
            description: clip(&s.description, 280),
            path: s.file_path,
            source: s.source,
        })
        .collect()
}

/// The skill's instructions, wrapped so relative references (`scripts/`,
/// `reference.md`) resolve against its folder. Accepts the name or, for
/// older transcripts, a `folder/name` path. `name#Section` loads one section
/// of a long skill (see [`in_parts`]); `name/reference.md` loads one of the
/// skill's own files, which the full load lists (see [`skill_files`]).
pub fn read_skill(slug: &str) -> Option<String> {
    invoke(slug, None)
}

/// [`read_skill`] with the user's request appended, for `/skill-name …`.
pub fn invoke(slug: &str, instructions: Option<&str>) -> Option<String> {
    let (slug, section) = match slug.split_once('#') {
        Some((slug, section)) => (slug, Some(section.trim())),
        None => (slug, None),
    };
    let slug = slug.trim().trim_matches('/');
    let skills = load_all();
    let find = |want: &str| {
        let want = want.to_lowercase();
        skills.iter().find(|s| {
            s.name.to_lowercase() == want || s.base_dir.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == want)
        })
    };
    // `name/reference.md`: one of the skill's files (its last part has a dot).
    // Anything else with a slash is an older `folder/name` slug.
    let file = slug.split_once('/').filter(|(_, rel)| rel.rsplit('/').next().is_some_and(|f| f.contains('.')));
    if let Some((skill, rel)) = file.and_then(|(name, rel)| Some((find(name)?, rel))) {
        let text = match skill_file(&skill.base_dir, rel) {
            Ok(text) => match section {
                Some(section) => one_section(text.trim(), section, &format!("{}/{rel}", skill.name)),
                None => in_parts(text.trim(), &format!("{}/{rel}", skill.name)),
            },
            Err(why) => why,
        };
        return Some(format_skill_invocation(skill, &text, instructions));
    }
    let skill = find(slug.rsplit('/').next().unwrap_or(slug))?;
    let raw = std::fs::read_to_string(&skill.file_path).ok()?;
    let body = parse_frontmatter(&raw).map(|fm| fm.body).unwrap_or(raw);
    let body = match section {
        Some(section) => one_section(body.trim(), section, &skill.name),
        None => in_parts(body.trim(), &skill.name) + &files_note(&skill.name, &skill_files(&skill.base_dir)),
    };
    Some(format_skill_invocation(skill, &body, instructions))
}

/// The files that come with a skill besides `SKILL.md`, relative to its
/// folder: a few levels deep, hidden ones and links skipped. It collects one
/// more than [`FILES_LIMIT`] so the listing can say there are more.
fn skill_files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if out.len() > FILES_LIMIT {
                return;
            }
            // Links are skipped, so the list never shows what's outside the folder.
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "__pycache__" {
                continue;
            }
            let path = e.path();
            if kind.is_dir() {
                if depth < 3 {
                    walk(root, &path, depth + 1, out);
                }
            } else if !(depth == 0 && name == "SKILL.md") {
                let rel = path.strip_prefix(root).unwrap_or(&path);
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out
}

const FILES_LIMIT: usize = 40;

/// The line under a full skill that says which files it has and how to load one.
fn files_note(name: &str, files: &[String]) -> String {
    if files.is_empty() {
        return String::new();
    }
    format!(
        "\n\n---\nThis skill comes with these files: {}. Load a text file with `read_skill(\"{name}/<file>\")` when the task needs it.",
        file_list(files)
    )
}

/// At most [`FILES_LIMIT`] file names, quoted, then "and more" if cut.
fn file_list(files: &[String]) -> String {
    let mut list: Vec<String> = files.iter().take(FILES_LIMIT).map(|f| format!("`{f}`")).collect();
    if files.len() > FILES_LIMIT {
        list.push("and more".into());
    }
    list.join(", ")
}

/// One of a skill's files as text, if it's inside the skill's folder.
fn skill_file(dir: &Path, rel: &str) -> Result<String, String> {
    // About what the `read` tool returns in one go.
    const MAX: u64 = 50_000;
    // Checked as text before touching the disk: plain names only, nothing
    // hidden, no `..`, roots, drive letters or UNC prefixes.
    let plain = !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(n) if !n.to_string_lossy().starts_with('.')));
    let inside = |p: &Path| dir.canonicalize().ok().zip(p.canonicalize().ok()).is_some_and(|(d, p)| p.starts_with(d));
    let path = dir.join(rel);
    if !plain || !path.is_file() || !inside(&path) {
        let files = skill_files(dir);
        return Err(format!("This skill has no file \"{rel}\". Its files: {}.", if files.is_empty() { "none".into() } else { file_list(&files) }));
    }
    if path.metadata().map(|m| m.len()).unwrap_or(0) > MAX {
        return Err(format!(
            "\"{rel}\" is too big to load at once. Use `read` on {} with offset and limit to see it in parts.",
            path.display()
        ));
    }
    std::fs::read(&path)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| format!("\"{rel}\" isn't a text file. Its path is {}.", path.display()))
}

/// Bodies longer than this load in parts. The Agent Skills spec asks for
/// bodies under about 5,000 tokens; a few bundled skills are 33k–45k
/// characters, and loading one whole cost that on every later call.
const BODY_BUDGET: usize = 24_000;

/// The fence a line opens or closes: its character and run length (three
/// or more backticks or tildes, after up to three spaces).
fn fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

/// A markdown body cut at its `## ` headings (outside code fences). The part
/// before the first heading has an empty title. A fence closes only on the
/// same character, at least as long and with nothing after it; one left open
/// runs to the end of the file, but the headings after it still split, so a
/// stray fence doesn't hide the rest of the skill.
fn sections(body: &str) -> Vec<(&str, &str)> {
    let mut starts = vec![0];
    let mut open: Option<(char, usize)> = None;
    let mut hidden = Vec::new(); // headings inside the open fence
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        match (open, fence(line)) {
            (None, Some(f)) => open = Some(f),
            (Some((c, n)), Some((c2, n2))) if c == c2 && n2 >= n && line.trim().chars().all(|x| x == c) => {
                open = None;
                hidden.clear();
            }
            _ if line.starts_with("## ") && at > 0 => {
                if open.is_some() { hidden.push(at) } else { starts.push(at) }
            }
            _ => {}
        }
        at += line.len();
    }
    starts.extend(hidden);
    starts.push(body.len());
    starts
        .windows(2)
        .map(|w| {
            let text = &body[w[0]..w[1]];
            let title = text.strip_prefix("## ").map(|t| t.lines().next().unwrap_or("").trim()).unwrap_or("");
            (title, text)
        })
        .collect()
}

/// [`sections`] with repeated titles numbered ("Examples", "Examples (2)"),
/// so each one can be loaded by name.
fn titled(body: &str) -> Vec<(String, &str)> {
    let all = sections(body);
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    all.iter()
        .map(|(t, text)| {
            let n = seen.entry(*t).or_insert(0);
            *n += 1;
            let title = if *n > 1 && !t.is_empty() { format!("{t} ({n})") } else { t.to_string() };
            (title, *text)
        })
        .collect()
}

/// A long body's sections in order while they fit [`BODY_BUDGET`] (a section
/// too big to fit is skipped, not cut), then the titles of the skipped ones
/// so the agent loads only what the task needs.
fn in_parts(body: &str, name: &str) -> String {
    if body.len() <= BODY_BUDGET {
        return body.to_string();
    }
    let mut out = String::new();
    let mut rest = Vec::new();
    for (title, text) in titled(body) {
        if out.is_empty() || out.len() + text.len() <= BODY_BUDGET {
            out.push_str(text);
        } else {
            rest.push(title);
        }
    }
    if rest.is_empty() {
        return out;
    }
    out = out.trim_end().to_string();
    out += &format!(
        "\n\n---\nThis skill is long, so the rest is in sections. Load the ones this task needs with `read_skill(\"{name}#<section>\")`:\n"
    );
    for title in rest {
        out += &format!("- {title}\n");
    }
    out
}

/// One `## ` section of a skill, matched by its title (numbered if repeated)
/// or the start of it.
fn one_section(body: &str, want: &str, name: &str) -> String {
    let all = titled(body);
    let want = want.trim_start_matches('#').trim().to_lowercase();
    let found = all.iter().find(|(t, _)| t.to_lowercase() == want).or_else(|| {
        all.iter().find(|(t, _)| !t.is_empty() && t.to_lowercase().starts_with(&want))
    });
    match found {
        Some((_, text)) => text.trim().to_string(),
        None => {
            let titles: Vec<&str> = all.iter().map(|(t, _)| t.as_str()).filter(|t| !t.is_empty()).collect();
            format!("{name} has no section \"{want}\". Its sections: {}.", titles.join("; "))
        }
    }
}

/// Skills for building software or art. They still load by name; they just
/// don't ride on every paperwork run.
const SPECIALIST_SKILLS: &[&str] = &[
    "academic-research", "algorithmic-art", "brand-guidelines", "claude-api", "frontend-design", "mcp-builder", "skill-creator",
    "slack-gif-creator", "theme-factory", "ui-ux-pro-max", "web-artifacts-builder", "webapp-testing",
];

pub fn format_for_system_prompt(include_specialist: bool) -> String {
    let skills: Vec<SkillMeta> = list_skills()
        .into_iter()
        .filter(|s| include_specialist || !SPECIALIST_SKILLS.contains(&s.slug.as_str()))
        .collect();
    render_listing(&skills)
}

/// zWork's own skills (the user's, the project's, bundled) get a line each;
/// skills found in other AI apps' folders are named on one line. Sorted A–Z
/// with one cap, a machine with Claude Code skills pushed `pdf`, `pptx` and
/// `xlsx` past the cut, and their descriptions were most of the prompt.
fn render_listing(skills: &[SkillMeta]) -> String {
    if skills.is_empty() {
        return "(none installed)".to_string();
    }
    const LIMIT: usize = 60;
    const OTHER_LIMIT: usize = 40;
    // Each entry is just enough to pick a skill by; `read_skill` loads the playbook.
    const PROMPT_DESCRIPTION_CHARS: usize = 150;
    let ours = |s: &&SkillMeta| matches!(s.source.as_str(), "user" | "project" | "bundled");
    // zWork's own skills come first and are never cut; the cap is on the user's.
    let bundled = skills.iter().filter(|s| s.source == "bundled");
    let own: Vec<&SkillMeta> = skills.iter().filter(|s| ours(s) && s.source != "bundled").collect();
    let other: Vec<&SkillMeta> = skills.iter().filter(|s| !ours(s)).collect();
    let mut lines: Vec<String> = bundled
        .chain(own.iter().copied().take(LIMIT))
        .map(|s| format!("- `{}` — {}", s.slug, clip(&s.description, PROMPT_DESCRIPTION_CHARS)))
        .collect();
    if own.len() > LIMIT {
        lines.push(format!("- …and {} more", own.len() - LIMIT));
    }
    if !other.is_empty() {
        let mut names: Vec<String> = other.iter().take(OTHER_LIMIT).map(|s| format!("`{}`", s.slug)).collect();
        if other.len() > OTHER_LIMIT {
            names.push(format!("and {} more", other.len() - OTHER_LIMIT));
        }
        lines.push(format!("\nAlso installed from the user's other AI apps, mostly for software work: {}.", names.join(", ")));
    }
    lines.join("\n")
}

fn clip(s: &str, n: usize) -> String {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= n {
        return clean;
    }
    let cut: String = clean.chars().take(n - 1).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skills_load_by_name_with_their_folder() {
        let names: Vec<String> = list_skills().into_iter().filter(|s| s.source == "bundled").map(|s| s.name).collect();
        if names.is_empty() {
            return; // no zWork-Skills checkout next to this build
        }
        assert!(names.iter().any(|n| n == "pdf"), "{names:?}");
        let pdf = read_skill("anthropic-skills/pdf").expect("path-style slug still resolves");
        assert!(pdf.starts_with("<skill name=\"pdf\""), "{}", &pdf[..80.min(pdf.len())]);
        assert!(pdf.contains("References are relative to"));
        assert!(!pdf.contains("\n---\nname:"), "frontmatter is stripped");
        if let Some(file) = skill_files(&crate::paths::skills_dir().join("anthropic-skills/pdf")).into_iter().find(|f| f.ends_with(".md")) {
            assert!(pdf.contains(&format!("`{file}`")), "the full load lists the skill's files");
            let one = read_skill(&format!("pdf/{file}")).expect("a file loads by name/path");
            assert!(one.starts_with("<skill name=\"pdf\"") && !one.contains("has no file"), "{}", &one[..200.min(one.len())]);
        }
        for big in ["uiux-pro-max", "skill-creator", "claude-api", "docx"] {
            let Some(out) = read_skill(big) else { continue };
            eprintln!("{big}: {} chars", out.len());
            assert!(out.len() < BODY_BUDGET + 2_000, "{big} loads in parts: {}", out.len());
        }
    }

    /// The Agent Skills spec asks for a SKILL.md body under about 5,000 tokens;
    /// at roughly 4 characters per token (an estimate) that is 20,000 characters.
    /// The limit is 21,000 so `docx` (20,372, the largest left whole) passes.
    #[test]
    fn bundled_skill_bodies_stay_under_the_spec_size() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../zWork-Skills");
        let mut checked = 0;
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.file_name().is_some_and(|n| n == "SKILL.md") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    // Every file a SKILL.md points at with `sections/...` is really there.
                    for part in text.split("`sections/").skip(1) {
                        let file = part.split('`').next().unwrap_or("");
                        assert!(path.parent().unwrap().join("sections").join(file).is_file(), "{}: missing sections/{file}", path.display());
                    }
                    // And no file in `sections/` goes unnamed, so none is left out of reach.
                    for f in std::fs::read_dir(path.parent().unwrap().join("sections")).into_iter().flatten().flatten() {
                        assert!(text.contains(&format!("`sections/{}`", f.file_name().to_string_lossy())), "{}: sections/{:?} is never mentioned", path.display(), f.file_name());
                    }
                    assert!(text.len() <= 21_000, "{} is {} characters; move detail into a file next to it", path.display(), text.len());
                    checked += 1;
                }
            }
        }
        assert!(checked == 0 || checked > 10, "found only {checked} bundled skills");
    }

    #[test]
    fn a_split_skill_opens_its_reference_file() {
        if !list_skills().iter().any(|s| s.name == "ui-ux-pro-max" || s.name == "uiux-pro-max") {
            return; // no zWork-Skills checkout next to this build
        }
        let main = read_skill("uiux-pro-max").expect("loads");
        assert!(main.contains("`sections/quick-reference.md`"), "the skill says when to open it");
        let part = read_skill("uiux-pro-max/sections/quick-reference.md").expect("the file loads");
        assert!(part.contains("## Quick Reference") && !part.contains("has no file"), "{}", &part[..200.min(part.len())]);
    }

    #[test]
    fn own_skills_listed_before_other_apps() {
        let meta = |slug: &str, source: &str| SkillMeta {
            slug: slug.into(),
            name: slug.into(),
            description: format!("{slug} playbook"),
            path: PathBuf::new(),
            source: source.into(),
        };
        let mut skills: Vec<SkillMeta> = (0..70).map(|i| meta(&format!("a-dev-{i:02}"), "claude")).collect();
        skills.push(meta("xlsx", "bundled"));
        let out = render_listing(&skills);
        assert!(out.starts_with("- `xlsx` — xlsx playbook"), "{out}");
        assert!(out.contains("`a-dev-00`") && out.contains("and 30 more"), "{out}");
        assert!(!out.contains("a-dev-00` —"), "other apps' skills carry no description");
    }

    #[test]
    fn bundled_skills_survive_the_listing_cap() {
        let meta = |slug: &str, source: &str| SkillMeta {
            slug: slug.into(),
            name: slug.into(),
            description: format!("{slug} playbook"),
            path: PathBuf::new(),
            source: source.into(),
        };
        // Sorted A-Z like list_skills: 70 user skills sort ahead of the bundled ones.
        let mut skills: Vec<SkillMeta> = (0..70).map(|i| meta(&format!("a-pack-{i:02}"), "user")).collect();
        skills.extend(["docx", "pptx", "xlsx"].map(|s| meta(s, "bundled")));
        skills.sort_by(|a, b| a.slug.cmp(&b.slug));
        let out = render_listing(&skills);
        for s in ["docx", "pptx", "xlsx"] {
            assert!(out.contains(&format!("- `{s}` — {s} playbook")), "{s} was cut: {out}");
        }
        assert!(out.contains("`a-pack-59`") && !out.contains("`a-pack-60`"), "{out}");
        assert!(out.contains("…and 10 more"), "{out}");
    }

    fn long_body() -> String {
        let filler = "word ".repeat(1_000); // 5,000 chars
        let mut body = format!("Intro.\n\n## Setup\n{filler}\n```md\n## Not a heading\n```\n");
        for i in 1..=8 {
            body += &format!("## Part {i}\n{filler}\n");
        }
        body
    }

    #[test]
    fn short_skills_load_whole() {
        let body = "Intro\n\n## One\ntext\n## Two\nmore";
        assert_eq!(in_parts(body, "x"), body);
    }

    #[test]
    fn long_skills_load_in_parts_with_an_outline() {
        let body = long_body();
        let out = in_parts(&body, "big");
        assert!(out.len() <= BODY_BUDGET + 400, "{}", out.len());
        assert!(out.starts_with("Intro.") && out.contains("## Setup"), "starts with the first sections");
        assert!(out.contains("read_skill(\"big#<section>\")"), "{out}");
        assert!(out.contains("\n- Part 8\n"), "lists what was left out");
        assert!(!out.contains("- Not a heading"), "headings in code blocks don't split");
        let kept = out.matches("\n## Part").count();
        let listed = out.matches("\n- Part").count();
        assert_eq!(kept + listed, 8, "every part is kept or listed once");
    }

    #[test]
    fn a_section_loads_on_its_own() {
        let body = long_body();
        let part = one_section(&body, "part 7", "big");
        assert!(part.starts_with("## Part 7\n") && !part.contains("## Part 8"), "{}", &part[..40]);
        assert!(one_section(&body, "Set", "big").starts_with("## Setup"), "prefix match");
        let missing = one_section(&body, "nope", "big");
        assert!(missing.contains("no section \"nope\"") && missing.contains("Part 3"), "{missing}");
    }

    #[test]
    fn a_skill_lists_its_files_and_loads_one() {
        let dir = std::env::temp_dir().join(format!("zwork-skill-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("scripts/.cache")).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: x\n---\nBody").unwrap();
        std::fs::write(dir.join("reference.md"), "Intro\n## Forms\nfill them").unwrap();
        std::fs::write(dir.join("scripts/fill.py"), "print(1)").unwrap();
        std::fs::write(dir.join("scripts/.cache/junk"), "x").unwrap();
        std::fs::write(dir.join("logo.png"), [0xff, 0xd8, 0xff, 0x00]).unwrap();
        let outside = dir.with_extension("outside.md");
        std::fs::write(&outside, "secret").unwrap();

        let files = skill_files(&dir);
        assert_eq!(files, ["logo.png", "reference.md", "scripts/fill.py"]);
        let note = files_note("x", &files);
        assert!(note.contains("`scripts/fill.py`") && note.contains("read_skill(\"x/<file>\")"), "{note}");
        assert_eq!(files_note("x", &[]), "");

        assert_eq!(skill_file(&dir, "reference.md").unwrap(), "Intro\n## Forms\nfill them");
        assert!(skill_file(&dir, "logo.png").unwrap_err().contains("isn't a text file"));
        let missing = skill_file(&dir, "nope.md").unwrap_err();
        assert!(missing.contains("no file \"nope.md\"") && missing.contains("reference.md"), "{missing}");
        let escape = format!("../{}", outside.file_name().unwrap().to_string_lossy());
        assert!(skill_file(&dir, &escape).is_err(), "stays inside the skill's folder");
        assert!(skill_file(&dir, &outside.to_string_lossy()).is_err(), "no absolute paths");

        // Hidden files stay hidden, even when asked for by name.
        std::fs::write(dir.join(".env"), "KEY=1").unwrap();
        assert!(skill_file(&dir, ".env").is_err());
        assert!(skill_file(&dir, "scripts/.cache/junk").is_err());

        // A big file points to `read` instead of loading.
        std::fs::write(dir.join("big.json"), "x".repeat(60_000)).unwrap();
        assert!(skill_file(&dir, "big.json").unwrap_err().contains("offset and limit"));
        std::fs::remove_file(dir.join("big.json")).unwrap();

        // Links out of the folder are neither listed nor loaded.
        #[cfg(unix)]
        {
            let away = dir.with_extension("away");
            std::fs::create_dir_all(&away).unwrap();
            std::fs::write(away.join("private.md"), "secret").unwrap();
            std::os::unix::fs::symlink(&away, dir.join("linked")).unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("link.md")).unwrap();
            let files = skill_files(&dir);
            assert!(!files.iter().any(|f| f.contains("private") || f.contains("link")), "{files:?}");
            assert!(skill_file(&dir, "link.md").is_err());
            assert!(skill_file(&dir, "linked/private.md").is_err());
            std::fs::remove_dir_all(&away).ok();
        }

        // Past the limit the list says "and more" and names no more than the limit.
        for i in 0..FILES_LIMIT + 5 {
            std::fs::write(dir.join(format!("f{i:02}.txt")), "x").unwrap();
        }
        let files = skill_files(&dir);
        let shown = file_list(&files);
        assert_eq!(shown.matches('`').count(), FILES_LIMIT * 2, "{shown}");
        assert!(shown.ends_with("and more"));
        assert!(skill_file(&dir, "nope.md").unwrap_err().ends_with("and more."));

        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_file(&outside).ok();
    }

    fn titles(body: &str) -> Vec<&str> {
        sections(body).into_iter().map(|(t, _)| t).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn a_fence_closes_only_on_its_own_kind() {
        // A shorter run or the other character inside a fence doesn't close it.
        let body = "Intro\n````md\n```\n## In\n~~~\n## Still in\n````\n## After\ntext\n";
        assert_eq!(titles(body), ["After"]);
        // Text after the backticks makes it an opener, not a closer.
        let body = "Intro\n```\n```js\n## In\n```\n## After\n";
        assert_eq!(titles(body), ["After"]);
        // Indented four spaces is code, not a fence.
        assert_eq!(titles("Intro\n    ```\n## After\n"), ["After"]);
    }

    #[test]
    fn an_unclosed_fence_doesnt_hide_the_rest() {
        let body = "Intro\n## One\n```\nnever closed\n## Two\ntext\n## Three\nmore";
        assert_eq!(titles(body), ["One", "Two", "Three"]);
        let parts: String = sections(body).into_iter().map(|(_, t)| t).collect();
        assert_eq!(parts, body, "the parts still add up to the whole body");
    }

    #[test]
    fn repeated_titles_are_numbered_and_load_by_number() {
        let filler = "word ".repeat(1_000);
        let mut body = format!("Intro.\n\n## Setup\n{filler}\n");
        for i in 1..=6 {
            body += &format!("## Examples\nexample set {i}\n{filler}\n");
        }
        let out = in_parts(&body, "big");
        assert!(out.contains("\n- Examples (6)\n") && !out.contains("- Examples\n"), "{out}");
        assert!(one_section(&body, "Examples (6)", "big").contains("example set 6"));
        assert!(one_section(&body, "examples (2)", "big").contains("example set 2"));
        assert!(one_section(&body, "Examples", "big").contains("example set 1"), "the plain title is the first");
        assert!(one_section(&body, "nope", "big").contains("Examples (3)"));
    }

    #[test]
    fn clip_counts_characters() {
        assert_eq!(clip("héllo  wörld", 6), "héllo…");
        assert_eq!(clip("a\nb", 10), "a b");
    }
}
