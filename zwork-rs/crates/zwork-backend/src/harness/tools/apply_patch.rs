//! `apply_patch`: apply a unified diff (git-style `---`/`+++`/`@@` hunks) to
//! one or more files in a single call. Every file is validated in memory
//! first, so a bad hunk fails the whole call without touching disk. Line
//! endings and a UTF-8 BOM are preserved, new files are created (with parent
//! folders) and `+++ /dev/null` deletes the old file.

use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ToolFuture};
use crate::harness::types::AbortSignal;

use super::file_mutation_queue::with_file_mutation_queue;
use super::path_utils::resolve_to_cwd;

pub const APPLY_PATCH_SNIPPET: &str = "Apply a unified diff patch (multi-file, atomic)";

static HUNK_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$").unwrap());

#[derive(Debug, Clone)]
struct Hunk {
    old_start: usize,
    new_start: usize,
    old_count: usize,
    new_count: usize,
    /// Body lines: `' '` context, `'-'` removed, `'+'` added.
    lines: Vec<(char, String)>,
    old_no_newline: bool,
    new_no_newline: bool,
}

#[derive(Debug, Clone)]
struct FilePatch {
    old_path: String,
    new_path: String,
    hunks: Vec<Hunk>,
}

struct PlannedFile {
    display: String,
    absolute: PathBuf,
    /// `None` deletes the file.
    content: Option<String>,
    added: usize,
    removed: usize,
    created: bool,
    deleted: bool,
}

pub struct ApplyPatchTool {
    cwd: PathBuf,
}

impl ApplyPatchTool {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into() }
    }
}

#[derive(serde::Deserialize)]
struct ApplyPatchArgs {
    patch: String,
    #[serde(default, alias = "dryRun")]
    dry_run: Option<bool>,
}

fn unquote_c(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Path from a `--- ` / `+++ ` header, without the tab-separated timestamp or
/// git's C-style quoting.
fn header_path(raw: &str) -> String {
    let s = raw.split('\t').next().unwrap_or(raw).trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        unquote_c(&s[1..s.len() - 1])
    } else {
        s.to_string()
    }
}

/// Drop git's `a/` and `b/` prefixes (and a leading `./`). Paths without a
/// prefix stay as written; `/dev/null` is handled by the caller.
fn strip_diff_prefix(path: &str) -> String {
    let p = path.trim();
    let p = p.strip_prefix("./").unwrap_or(p);
    p.strip_prefix("a/")
        .or_else(|| p.strip_prefix("b/"))
        .unwrap_or(p)
        .to_string()
}

fn is_dev_null(path: &str) -> bool {
    path.trim().eq_ignore_ascii_case("/dev/null")
}

fn parse_hunks(lines: &[&str], start: usize) -> Result<(Vec<Hunk>, usize), String> {
    let mut hunks = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("--- ") && i + 1 < lines.len() && lines[i + 1].starts_with("+++ ") {
            break;
        }
        if line.starts_with("diff --git ") || line.starts_with("diff --cc ") {
            break;
        }
        let Some(caps) = HUNK_HEADER.captures(line) else {
            // Header metadata between file sections, or trailing prose.
            if line.starts_with("@@") {
                return Err(format!("Invalid hunk header: {}", line.trim()));
            }
            i += 1;
            continue;
        };
        let old_start: usize = caps[1].parse().unwrap_or(0);
        let old_count: usize = caps.get(2).map_or(1, |m| m.as_str().parse().unwrap_or(1));
        let new_start: usize = caps[3].parse().unwrap_or(0);
        let new_count: usize = caps.get(4).map_or(1, |m| m.as_str().parse().unwrap_or(1));
        i += 1;

        let mut body: Vec<(char, String)> = Vec::new();
        let mut old_seen = 0usize;
        let mut new_seen = 0usize;
        let mut old_no_newline = false;
        let mut new_no_newline = false;
        let mut last_tag: Option<char> = None;
        let has_counts = old_count > 0 || new_count > 0;
        while i < lines.len() {
            if has_counts && old_seen >= old_count && new_seen >= new_count {
                break;
            }
            let l = lines[i];
            if l.starts_with("@@") || l.starts_with("diff --git ") || l.starts_with("diff --cc ") {
                break;
            }
            if l.starts_with("--- ") && i + 1 < lines.len() && lines[i + 1].starts_with("+++ ") {
                break;
            }
            if l.starts_with('\\') {
                match last_tag {
                    Some('-') => old_no_newline = true,
                    Some('+') => new_no_newline = true,
                    Some(' ') => {
                        old_no_newline = true;
                        new_no_newline = true;
                    }
                    _ => {}
                }
                i += 1;
                continue;
            }
            let parsed: Option<(char, String)> = if let Some(t) = l.strip_prefix(' ') {
                Some((' ', t.to_string()))
            } else if let Some(t) = l.strip_prefix('+') {
                Some(('+', t.to_string()))
            } else if let Some(t) = l.strip_prefix('-') {
                Some(('-', t.to_string()))
            } else if l.is_empty() {
                // Some editors strip the single space from blank context lines.
                Some((' ', String::new()))
            } else {
                None
            };
            let Some((tag, text)) = parsed else {
                // Trailing prose or another section header: end this hunk.
                break;
            };
            match tag {
                ' ' => {
                    old_seen += 1;
                    new_seen += 1;
                }
                '-' => old_seen += 1,
                '+' => new_seen += 1,
                _ => {}
            }
            last_tag = Some(tag);
            body.push((tag, text));
            i += 1;
        }
        if body.is_empty() && has_counts {
            return Err(format!("Hunk at line {} has a header but no body lines.", old_start));
        }
        hunks.push(Hunk { old_start, new_start, old_count, new_count, lines: body, old_no_newline, new_no_newline });
    }
    Ok((hunks, i))
}

fn parse_patch(patch: &str) -> Result<Vec<FilePatch>, String> {
    let cleaned: Vec<&str> = patch
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.starts_with('`'))
        .collect();
    let mut files: Vec<FilePatch> = Vec::new();
    let mut i = 0usize;
    while i < cleaned.len() {
        let line = cleaned[i];
        if line.starts_with("GIT binary patch") || line.starts_with("Binary files ") {
            return Err("Binary patches are not supported by apply_patch. Write the file or use bash.".into());
        }
        if line.starts_with("--- ") && i + 1 < cleaned.len() && cleaned[i + 1].starts_with("+++ ") {
            let old_path = header_path(&line[4..]);
            let new_path = header_path(&cleaned[i + 1][4..]);
            if old_path.is_empty() && new_path.is_empty() {
                return Err("Patch file header is missing both paths.".into());
            }
            let (hunks, next) = parse_hunks(&cleaned, i + 2)?;
            let create = is_dev_null(&old_path);
            let delete = is_dev_null(&new_path);
            if hunks.is_empty() && !create && !delete {
                let target = if new_path.is_empty() { old_path.as_str() } else { new_path.as_str() };
                return Err(format!("No hunks found for {target}. A hunk header looks like @@ -1,3 +1,3 @@."));
            }
            files.push(FilePatch { old_path, new_path, hunks });
            i = next;
        } else {
            i += 1;
        }
    }
    if files.is_empty() {
        return Err(
            "No file patches found. Provide a unified diff: `--- a/path` then `+++ b/path` (or /dev/null for new/deleted files), then `@@ -old,n +new,n @@` hunks with lines starting with a space, `-` or `+`."
                .into(),
        );
    }
    Ok(files)
}

/// The files `patch` would write, and whether it deletes them: read by the same
/// parser that applies it, so the permission check can't see something else.
pub fn targets(patch: &str) -> Vec<(String, bool)> {
    let Ok(files) = parse_patch(patch) else { return Vec::new() }; // applying fails the same way
    files
        .iter()
        .map(|f| if is_dev_null(&f.new_path) { (strip_diff_prefix(&f.old_path), true) } else { (strip_diff_prefix(&f.new_path), false) })
        .collect()
}

struct ParsedText {
    bom: String,
    eol: &'static str,
    lines: Vec<String>,
    trailing_newline: bool,
}

fn parse_existing(raw: &str) -> ParsedText {
    let (bom, rest) = match raw.strip_prefix('\u{feff}') {
        Some(r) => ("\u{feff}".to_string(), r),
        None => (String::new(), raw),
    };
    let eol = if rest.contains("\r\n") {
        "\r\n"
    } else if rest.contains('\r') && !rest.contains('\n') {
        "\r"
    } else {
        "\n"
    };
    let norm = rest.replace("\r\n", "\n").replace('\r', "\n");
    let trailing_newline = norm.ends_with('\n');
    let body = if trailing_newline { &norm[..norm.len() - 1] } else { norm.as_str() };
    let lines: Vec<String> = if body.is_empty() {
        if trailing_newline {
            vec![String::new()]
        } else {
            Vec::new()
        }
    } else {
        body.split('\n').map(str::to_string).collect()
    };
    ParsedText { bom, eol, lines, trailing_newline }
}

fn render_text(bom: &str, eol: &str, lines: &[String], trailing_newline: bool) -> String {
    let mut out = String::from(bom);
    out.push_str(&lines.join(eol));
    if trailing_newline && !lines.is_empty() {
        out.push_str(eol);
    }
    out
}

fn hunk_preview(lines: &[(char, String)]) -> String {
    lines
        .iter()
        .take(6)
        .map(|(tag, text)| {
            let shown: String = text.chars().take(100).collect();
            format!("{tag}{shown}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_block(lines: &[String], block: &[String], base: usize, min_index: usize) -> Option<usize> {
    let n = lines.len();
    let m = block.len();
    if m == 0 || m > n {
        return None;
    }
    let lo = min_index.min(n - m);
    let hi = n - m;
    if lo > hi {
        return None;
    }
    let mut candidates: Vec<usize> = (lo..=hi).collect();
    candidates.sort_by_key(|&i| (i as isize - base as isize).unsigned_abs());
    // Exact matches win over trailing-whitespace tolerant ones, nearest first.
    for exact in [true, false] {
        for &i in &candidates {
            let slice = &lines[i..i + m];
            let matched = if exact {
                slice == block
            } else {
                slice.iter().zip(block).all(|(a, b)| a.trim_end() == b.trim_end())
            };
            if matched {
                return Some(i);
            }
        }
    }
    None
}

struct Applied {
    text: String,
    added: usize,
    removed: usize,
}

fn apply_hunks(
    existing: Option<&str>,
    hunks: &[Hunk],
    target: &str,
    create: bool,
    delete: bool,
) -> Result<Applied, String> {
    let parsed = match existing {
        Some(raw) => parse_existing(raw),
        None => ParsedText { bom: String::new(), eol: "\n", lines: Vec::new(), trailing_newline: false },
    };
    let mut lines = parsed.lines;
    let mut cursor = 0usize;
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut trailing_newline = if create { !lines.is_empty() } else { parsed.trailing_newline };

    for (hi, hunk) in hunks.iter().enumerate() {
        let old_block: Vec<String> = hunk
            .lines
            .iter()
            .filter(|(t, _)| *t == ' ' || *t == '-')
            .map(|(_, s)| s.clone())
            .collect();
        let new_block: Vec<String> = hunk
            .lines
            .iter()
            .filter(|(t, _)| *t == ' ' || *t == '+')
            .map(|(_, s)| s.clone())
            .collect();
        let hunk_added = hunk.lines.iter().filter(|(t, _)| *t == '+').count();
        let hunk_removed = hunk.lines.iter().filter(|(t, _)| *t == '-').count();

        if old_block.is_empty() {
            // Pure insertion. `old_start` is the number of lines that come
            // before the insertion point (0 for a new file).
            let at = hunk.old_start.min(lines.len()).max(cursor.min(lines.len()));
            let at = at.min(lines.len());
            let count = new_block.len();
            lines.splice(at..at, new_block);
            cursor = at + count;
            added += hunk_added;
        } else {
            let base = if hunk.old_start == 0 { 0 } else { hunk.old_start - 1 };
            let base = base.min(lines.len());
            let Some(idx) = find_block(&lines, &old_block, base, cursor) else {
                return Err(format!(
                    "Hunk #{} does not apply to {target} (expected {} line(s) starting near line {}):\n{}",
                    hi + 1,
                    old_block.len(),
                    base + 1,
                    hunk_preview(&hunk.lines)
                ));
            };
            let old_len = old_block.len();
            let new_len = new_block.len();
            lines.splice(idx..idx + old_len, new_block);
            cursor = idx + new_len;
            added += hunk_added;
            removed += hunk_removed;
        }
        if hi + 1 == hunks.len() {
            if hunk.new_no_newline {
                trailing_newline = false;
            } else if create {
                trailing_newline = !lines.is_empty();
            }
        }
    }

    if delete && !lines.is_empty() {
        return Err(format!(
            "Delete hunks for {target} left {} line(s) behind; the patch must remove every line of a deleted file.",
            lines.len()
        ));
    }

    let text = render_text(&parsed.bom, parsed.eol, &lines, trailing_newline);
    Ok(Applied { text, added, removed })
}

fn plan_file(patch: &FilePatch, cwd: &std::path::Path) -> Result<PlannedFile, String> {
    let create = is_dev_null(&patch.old_path);
    let delete = is_dev_null(&patch.new_path);
    let old_rel = if create { String::new() } else { strip_diff_prefix(&patch.old_path) };
    let new_rel = if delete { String::new() } else { strip_diff_prefix(&patch.new_path) };
    let display = if delete { old_rel.clone() } else { new_rel.clone() };
    if display.trim().is_empty() {
        return Err("Patch file header has an empty path.".into());
    }
    let absolute = resolve_to_cwd(&display, cwd);

    if create {
        if absolute.exists() {
            return Err(format!(
                "Cannot create {display}: the file already exists. Use update hunks (--- a/{display} / +++ b/{display}) to change it."
            ));
        }
        let applied = apply_hunks(None, &patch.hunks, &display, true, false)?;
        return Ok(PlannedFile {
            display,
            absolute,
            content: Some(applied.text),
            added: applied.added,
            removed: 0,
            created: true,
            deleted: false,
        });
    }

    // For an update the old and new paths name the same file; a rename (old
    // path differs) starts from the old file's contents and writes the new one.
    let old_abs = resolve_to_cwd(&old_rel, cwd);
    let source_abs = if old_abs.exists() { old_abs.clone() } else { absolute.clone() };
    let raw = std::fs::read(&source_abs).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("Could not apply patch: {display} does not exist. To create a new file, use `--- /dev/null` and `+++ b/{display}`.")
        } else {
            format!("Could not read {display}: {e}")
        }
    })?;
    let raw = String::from_utf8(raw).map_err(|_| format!("Could not apply patch: {display} is not plain UTF-8 text."))?;
    let applied = apply_hunks(Some(&raw), &patch.hunks, &display, false, delete)?;
    if delete {
        return Ok(PlannedFile { display, absolute, content: None, added: 0, removed: applied.removed, created: false, deleted: true });
    }
    let renamed = source_abs != absolute;
    Ok(PlannedFile {
        display,
        absolute,
        content: Some(applied.text),
        added: applied.added,
        removed: applied.removed,
        created: renamed,
        deleted: false,
    })
}

impl AgentTool for ApplyPatchTool {
    fn name(&self) -> &str {
        "apply_patch"
    }
    fn description(&self) -> &str {
        "Apply a unified diff patch to one or more files in one call. Use git-style headers (`--- a/path`, `+++ b/path`, `/dev/null` for new or deleted files) and `@@ -old,n +new,n @@` hunks with lines starting with a space (context), `-` (removed) or `+` (added). Every hunk is checked in memory before any file is written, so a bad hunk changes nothing. Preserves line endings and BOM; creates parent folders for new files. Prefer this over many separate edit calls for multi-file or diff-shaped changes."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "patch": { "type": "string", "description": "Unified diff text with one or more file sections (---/+++/@@ hunks). Paths are relative to the working directory; git a/ and b/ prefixes are accepted." },
                "dry_run": { "type": "boolean", "description": "Check that the patch applies and report what would change without writing files (default: false)" }
            },
            "required": ["patch"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some(APPLY_PATCH_SNIPPET)
    }
    fn prompt_guidelines(&self) -> Vec<String> {
        vec![
            "Use apply_patch for multi-file changes or when you already have a unified diff; use edit for small single-file replacements.".to_string(),
            "Every hunk is validated before anything is written, so a failed patch leaves all files untouched; fix the hunk context and retry.".to_string(),
        ]
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            let args: ApplyPatchArgs = serde_json::from_value(params).map_err(|e| format!("Invalid apply_patch arguments: {e}"))?;
            if signal.map(|s| s.is_aborted()).unwrap_or(false) {
                return Err("Operation aborted".into());
            }
            if args.patch.trim().is_empty() {
                return Err("Patch is empty.".into());
            }
            let dry_run = args.dry_run.unwrap_or(false);
            let files = parse_patch(&args.patch)?;

            // Phase 1: validate and build every file's new contents in memory.
            let mut planned: Vec<PlannedFile> = Vec::new();
            for fp in &files {
                let plan = plan_file(fp, &self.cwd)?;
                if let Some(existing) = planned.iter().find(|p| p.absolute == plan.absolute) {
                    return Err(format!(
                        "Patch touches {} more than once ({} and {}); combine the hunks into one file section.",
                        plan.display, existing.display, plan.display
                    ));
                }
                planned.push(plan);
            }

            // Phase 2: write. Nothing has been touched yet, so an abort here
            // still leaves the workspace as it was.
            if !dry_run {
                if signal.map(|s| s.is_aborted()).unwrap_or(false) {
                    return Err("Operation aborted".into());
                }
                for plan in &planned {
                    let absolute = plan.absolute.clone();
                    let content = plan.content.clone();
                    let display = plan.display.clone();
                    let written = with_file_mutation_queue(&absolute, || {
                        let absolute = absolute.clone();
                        let content = content.clone();
                        let display = display.clone();
                        Box::pin(async move {
                            match content {
                                Some(text) => {
                                    if let Some(parent) = absolute.parent() {
                                        tokio::fs::create_dir_all(parent)
                                            .await
                                            .map_err(|e| format!("Could not create folder for {display}: {e}"))?;
                                    }
                                    tokio::fs::write(&absolute, text.as_bytes())
                                        .await
                                        .map_err(|e| format!("Could not write {display}: {e}"))
                                }
                                None => match tokio::fs::remove_file(&absolute).await {
                                    Ok(()) => Ok(()),
                                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                                    Err(e) => Err(format!("Could not delete {display}: {e}")),
                                },
                            }
                        })
                    })
                    .await;
                    written?;
                }
            }

            let summary: Vec<String> = planned
                .iter()
                .map(|p| {
                    let tag = if p.deleted {
                        ", deleted".to_string()
                    } else if p.created {
                        ", new file".to_string()
                    } else {
                        String::new()
                    };
                    format!("{} (+{}/-{}{})", p.display, p.added, p.removed, tag)
                })
                .collect();
            let n = planned.len();
            let text = if dry_run {
                format!("Dry run: patch applies cleanly to {n} file(s): {}.", summary.join(", "))
            } else if n == 1 {
                format!("Applied patch to {}.", summary[0])
            } else {
                format!("Applied patch to {n} file(s): {}.", summary.join(", "))
            };
            let file_details: Vec<Value> = planned
                .iter()
                .map(|p| {
                    json!({
                        "path": p.display,
                        "added": p.added,
                        "removed": p.removed,
                        "created": p.created,
                        "deleted": p.deleted,
                    })
                })
                .collect();
            Ok(AgentToolResult::text(text).with_details(json!({ "files": file_details, "dry_run": dry_run })))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn noop() -> AgentToolUpdateCallback {
        Arc::new(|_| {})
    }

    fn tmpdir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zwork-apply-patch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn updates_a_file_with_offset_and_multiple_hunks() {
        let dir = tmpdir();
        std::fs::write(dir.join("app.rs"), "fn one() {\n    let a = 1;\n}\n\nfn two() {\n    let b = 2;\n}\n\nfn three() {\n    let c = 3;\n}\n").unwrap();
        let patch = "diff --git a/app.rs b/app.rs\nindex 111..222 100644\n--- a/app.rs\n+++ b/app.rs\n@@ -1,4 +1,4 @@\n fn one() {\n-    let a = 1;\n+    let a = 10;\n }\n \n@@ -7,4 +7,6 @@ fn two() {\n fn three() {\n-    let c = 3;\n+    let c = 30;\n+    // added\n+    let d = 40;\n }\n";
        let tool = ApplyPatchTool::new(&dir);
        let r = tool.execute("1", json!({ "patch": patch }), None, noop()).await.unwrap();
        assert!(r.text_content().starts_with("Applied patch to app.rs (+4/-2)"), "{}", r.text_content());
        assert_eq!(
            std::fs::read_to_string(dir.join("app.rs")).unwrap(),
            "fn one() {\n    let a = 10;\n}\n\nfn two() {\n    let b = 2;\n}\n\nfn three() {\n    let c = 30;\n    // added\n    let d = 40;\n}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn creates_updates_and_deletes_across_files_and_keeps_crlf_bom() {
        let dir = tmpdir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/old.txt"), "\u{FEFF}alpha\r\nbeta\r\n").unwrap();
        std::fs::write(dir.join("gone.txt"), "bye\n").unwrap();
        let patch = "--- a/src/old.txt\n+++ b/src/old.txt\n@@ -1,2 +1,2 @@\n alpha\n-beta\n+BETA\n--- /dev/null\n+++ b/src/new/deep/file.txt\n@@ -0,0 +1,2 @@\n+hello\n+world\n--- a/gone.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-bye\n";
        let tool = ApplyPatchTool::new(&dir);
        let r = tool.execute("1", json!({ "patch": patch }), None, noop()).await.unwrap();
        assert!(r.text_content().contains("Applied patch to 3 file(s)"), "{}", r.text_content());
        assert_eq!(std::fs::read_to_string(dir.join("src/old.txt")).unwrap(), "\u{FEFF}alpha\r\nBETA\r\n");
        assert_eq!(std::fs::read_to_string(dir.join("src/new/deep/file.txt")).unwrap(), "hello\nworld\n");
        assert!(!dir.join("gone.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_bad_hunk_leaves_every_file_untouched() {
        let dir = tmpdir();
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(dir.join("b.txt"), "keep\n").unwrap();
        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n-one\n+ONE\n two\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-missing\n+changed\n";
        let tool = ApplyPatchTool::new(&dir);
        let err = tool.execute("1", json!({ "patch": patch }), None, noop()).await.unwrap_err();
        assert!(err.contains("Hunk #1 does not apply to b.txt"), "{err}");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\ntwo\n");
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "keep\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn dry_run_reports_without_writing() {
        let dir = tmpdir();
        std::fs::write(dir.join("x.txt"), "abc\n").unwrap();
        let patch = "--- a/x.txt\n+++ b/x.txt\n@@ -1 +1 @@\n-abc\n+xyz\n";
        let tool = ApplyPatchTool::new(&dir);
        let r = tool.execute("1", json!({ "patch": patch, "dry_run": true }), None, noop()).await.unwrap();
        assert!(r.text_content().starts_with("Dry run: patch applies cleanly to 1 file(s)"), "{}", r.text_content());
        assert_eq!(std::fs::read_to_string(dir.join("x.txt")).unwrap(), "abc\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn no_newline_marker_is_honoured_and_bad_input_is_clear() {
        let dir = tmpdir();
        std::fs::write(dir.join("n.txt"), "a\nb").unwrap();
        let patch = "--- a/n.txt\n+++ b/n.txt\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file\n";
        let tool = ApplyPatchTool::new(&dir);
        tool.execute("1", json!({ "patch": patch }), None, noop()).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("n.txt")).unwrap(), "a\nc");

        let err = tool.execute("2", json!({ "patch": "just some text" }), None, noop()).await.unwrap_err();
        assert!(err.contains("No file patches found"), "{err}");
        let exists = tool
            .execute("3", json!({ "patch": "--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1 @@\n+x\n" }), None, noop())
            .await
            .unwrap_err();
        assert!(exists.contains("already exists"), "{exists}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
