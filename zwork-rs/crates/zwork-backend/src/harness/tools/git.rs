//! `git`: structured git operations for coding work — status, diff, log,
//! show, branch (list / switch / create), add and commit. Anything that
//! reaches the network or rewrites history stays in `bash` (where the
//! permission gate sees it).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ToolFuture};
use crate::harness::types::AbortSignal;

use super::path_utils::resolve_to_cwd;
use super::truncate::{format_size, truncate_head, TruncationOptions, DEFAULT_MAX_BYTES};

pub const GIT_SNIPPET: &str = "Inspect git status, diffs, history and staging/commits";

const READ_ONLY_ACTIONS: &[&str] = &["status", "diff", "log", "show", "branch"];
const ALL_ACTIONS: &[&str] = &["status", "diff", "log", "show", "branch", "add", "commit"];
const GIT_TIMEOUT_SECS: u64 = 30;

pub struct GitTool {
    cwd: PathBuf,
    /// Plan mode: only non-mutating actions are offered and accepted.
    read_only_only: bool,
}

impl GitTool {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into(), read_only_only: false }
    }

    pub fn read_only_only(mut self, read_only: bool) -> Self {
        self.read_only_only = read_only;
        self
    }
}

#[derive(serde::Deserialize)]
struct GitArgs {
    action: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, alias = "ref")]
    reference: Option<String>,
    #[serde(default)]
    staged: Option<bool>,
    #[serde(default, alias = "statOnly", alias = "stat_only")]
    stat_only: Option<bool>,
    #[serde(default)]
    limit: Option<f64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    all: Option<bool>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    create: Option<bool>,
    #[serde(default)]
    context: Option<f64>,
}

async fn git(cwd: &Path, args: &[String], timeout_secs: u64) -> Result<String, String> {
    let action = args.first().map(String::as_str).unwrap_or("").to_string();
    let mut cmd = tokio::process::Command::new("git");
    cmd.current_dir(cwd)
        .args(["--no-pager", "-c", "core.quotepath=false", "-c", "core.fsmonitor=false"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = match tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output()).await {
        Err(_) => return Err(format!("git {action} timed out after {timeout_secs} seconds.")),
        Ok(Err(e)) => {
            return Err(format!(
                "Could not run git: {e}. Is git installed and on PATH? If not, install git or use bash with another tool."
            ))
        }
        Ok(Ok(o)) => o,
    };
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n");
    if output.status.success() {
        let combined = match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
            (false, true) => stdout,
            (true, false) => stderr,
            (false, false) => format!("{}\n{}", stdout.trim_end(), stderr),
            (true, true) => String::new(),
        };
        Ok(combined)
    } else {
        let combined = format!("{}{}", stdout.trim(), stderr.trim());
        let combined = combined.trim();
        Err(if combined.is_empty() {
            format!("git {action} failed with exit code {:?}.", output.status.code())
        } else {
            format!("git {action} failed: {combined}")
        })
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

async fn dispatch(cwd: &Path, args: &GitArgs, action: &str) -> Result<String, String> {
    let path = args.path.as_deref().map(str::trim).filter(|p| !p.is_empty());
    let reference = args.reference.as_deref().map(str::trim).filter(|r| !r.is_empty());
    let branch = args.branch.as_deref().map(str::trim).filter(|b| !b.is_empty());
    // `--output=file` as a ref would make a reading action write a file.
    if let Some(bad) = [reference, branch].into_iter().flatten().find(|v| v.starts_with('-')) {
        return Err(format!("'{bad}' is not a branch or commit name."));
    }
    let path_arg = |rel: &str| resolve_to_cwd(rel, cwd).to_string_lossy().to_string();

    match action {
        "status" => {
            let out = git(cwd, &[s("status"), s("--short"), s("--branch")], GIT_TIMEOUT_SECS).await?;
            if out.trim().is_empty() {
                Ok("Working tree clean.".into())
            } else {
                Ok(out.trim_end().to_string())
            }
        }
        "diff" => {
            let mut cmd = vec![s("diff"), s("--no-ext-diff"), s("--no-textconv")];
            if args.stat_only.unwrap_or(false) {
                cmd.push(s("--stat"));
            }
            if let Some(c) = args.context.filter(|c| *c >= 0.0) {
                cmd.push(format!("-U{}", (c as u32).min(20)));
            }
            if args.staged.unwrap_or(false) {
                cmd.push(s("--staged"));
            }
            if let Some(r) = reference {
                cmd.push(s(r));
            }
            if let Some(p) = path {
                cmd.push(s("--"));
                cmd.push(path_arg(p));
            }
            let out = git(cwd, &cmd, GIT_TIMEOUT_SECS).await?;
            if out.trim().is_empty() {
                Ok(if args.staged.unwrap_or(false) {
                    "No staged changes.".into()
                } else if reference.is_some() {
                    format!("No changes compared with {}.", reference.unwrap_or(""))
                } else {
                    "No changes.".into()
                })
            } else {
                Ok(out.trim_end().to_string())
            }
        }
        "log" => {
            let limit = args.limit.map(|l| (l as usize).clamp(1, 200)).unwrap_or(20);
            let mut cmd = vec![s("log"), s("--oneline"), s("--decorate"), format!("-n{limit}")];
            if let Some(r) = reference {
                cmd.push(s(r));
            }
            if let Some(p) = path {
                cmd.push(s("--"));
                cmd.push(path_arg(p));
            }
            let out = git(cwd, &cmd, GIT_TIMEOUT_SECS).await?;
            Ok(out.trim_end().to_string())
        }
        "show" => {
            let target = reference.unwrap_or("HEAD");
            let mut cmd = vec![s("show"), s("--no-ext-diff"), s("--no-textconv"), s("--stat"), s("--patch"), s(target)];
            if let Some(p) = path {
                cmd.push(s("--"));
                cmd.push(path_arg(p));
            }
            let out = git(cwd, &cmd, GIT_TIMEOUT_SECS).await?;
            Ok(out.trim_end().to_string())
        }
        "branch" => {
            match branch {
                None => {
                    let out = git(cwd, &[s("branch"), s("-a"), s("-vv")], GIT_TIMEOUT_SECS).await?;
                    if out.trim().is_empty() {
                        Ok("No branches yet (no commits in this repository).".into())
                    } else {
                        Ok(out.trim_end().to_string())
                    }
                }
                Some(name) => {
                    if args.create.unwrap_or(false) {
                        let out = git(cwd, &[s("switch"), s("-c"), s(name)], GIT_TIMEOUT_SECS).await?;
                        let shown = out.trim();
                        Ok(if shown.is_empty() { format!("Switched to new branch {name}.") } else { shown.to_string() })
                    } else {
                        let out = git(cwd, &[s("switch"), s(name)], GIT_TIMEOUT_SECS).await?;
                        let shown = out.trim();
                        Ok(if shown.is_empty() { format!("Switched to branch {name}.") } else { shown.to_string() })
                    }
                }
            }
        }
        "add" => {
            let mut paths: Vec<String> = args
                .files
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|f| f.trim().to_string())
                .filter(|f| !f.is_empty())
                .collect();
            if paths.is_empty() {
                if let Some(p) = path {
                    paths.push(p.to_string());
                }
            }
            if paths.is_empty() {
                return Err("git add needs files: [\"path\", ...] (or path). Example: {\"action\":\"add\",\"files\":[\"src/lib.rs\"]}".into());
            }
            let mut cmd = vec![s("add"), s("--")];
            cmd.extend(paths.iter().map(|p| path_arg(p)));
            git(cwd, &cmd, GIT_TIMEOUT_SECS).await?;
            Ok(format!("Staged {} path(s): {}.", paths.len(), paths.join(", ")))
        }
        "commit" => {
            let message = args.message.as_deref().map(str::trim).filter(|m| !m.is_empty()).ok_or_else(|| {
                "git commit needs a non-empty message. Example: {\"action\":\"commit\",\"message\":\"Fix parser\",\"files\":[\"src/lib.rs\"]}".to_string()
            })?;
            let files: Vec<String> = args
                .files
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|f| f.trim().to_string())
                .filter(|f| !f.is_empty())
                .collect();
            let mut cmd = vec![s("commit"), s("-m"), s(message)];
            if !files.is_empty() {
                cmd.push(s("--"));
                cmd.extend(files.iter().map(|p| path_arg(p)));
            } else if args.all.unwrap_or(false) {
                cmd.push(s("-a"));
            }
            let out = git(cwd, &cmd, GIT_TIMEOUT_SECS).await?;
            let trimmed = out.trim();
            if trimmed.is_empty() {
                Ok("Committed.".into())
            } else {
                Ok(trimmed.to_string())
            }
        }
        other => Err(format!("Unknown git action '{other}'. Valid actions: {}.", ALL_ACTIONS.join(", "))),
    }
}

impl AgentTool for GitTool {
    fn name(&self) -> &str {
        "git"
    }
    fn description(&self) -> &str {
        "Run a git operation in the workspace. Actions: `status` (short status + branch); `diff` (unstaged changes; optional staged, stat_only, context, ref, path); `log` (recent commits, optional limit/ref/path); `show` (a commit's patch and stats, default HEAD); `branch` (list local+remote branches, or switch with branch, or create and switch with branch + create: true); `add` (stage files); `commit` (message required; optional files to commit only those paths, or all: true for tracked changes). Use bash for push, pull, fetch, rebase and other network or history-rewriting commands."
    }
    fn parameters(&self) -> Value {
        let actions: Vec<&str> = if self.read_only_only { READ_ONLY_ACTIONS.to_vec() } else { ALL_ACTIONS.to_vec() };
        json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": actions, "description": "Git operation to run" },
                "path": { "type": "string", "description": "Optional file or folder to limit diff/log/show to (relative to the working directory)" },
                "ref": { "type": "string", "description": "Optional git ref for diff (e.g. HEAD~1, main), log (branch/commit) or show (default HEAD)" },
                "staged": { "type": "boolean", "description": "For diff: show staged changes instead of unstaged (default false)" },
                "stat_only": { "type": "boolean", "description": "For diff: show a change summary instead of the full patch" },
                "context": { "type": "number", "description": "For diff: lines of context around changes (0-20, default git's 3)" },
                "limit": { "type": "number", "description": "For log: number of commits to show (default 20, max 200)" },
                "files": { "type": "array", "items": { "type": "string" }, "description": "For add: paths to stage. For commit: optional paths to commit (staged or not)" },
                "all": { "type": "boolean", "description": "For commit: stage and commit all tracked modified files (-a)" },
                "message": { "type": "string", "description": "For commit: the commit message" },
                "branch": { "type": "string", "description": "For branch: name to switch to or create. Omit to list branches" },
                "create": { "type": "boolean", "description": "For branch with a name: create the branch and switch to it (default false = switch to existing)" }
            },
            "required": ["action"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some(GIT_SNIPPET)
    }
    fn prompt_guidelines(&self) -> Vec<String> {
        vec![
            "Use git status and git diff before and after changes to confirm what changed.".to_string(),
            "Commit only when the user asks; never push from the git tool (git push goes through bash and the permission gate).".to_string(),
        ]
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            if signal.map(|s| s.is_aborted()).unwrap_or(false) {
                return Err("Operation aborted".into());
            }
            let args: GitArgs = serde_json::from_value(params).map_err(|e| format!("Invalid git arguments: {e}"))?;
            let action = args.action.trim().to_ascii_lowercase();
            let is_read_only = matches!(action.as_str(), "status" | "diff" | "log" | "show")
                || (action == "branch" && args.branch.as_deref().map_or(true, |b| b.trim().is_empty()));
            if !ALL_ACTIONS.contains(&action.as_str()) {
                return Err(format!("Unknown git action '{}'. Valid actions: {}.", args.action, ALL_ACTIONS.join(", ")));
            }
            if self.read_only_only && !is_read_only {
                return Err(format!("git {action} changes the repository, so it is not available in plan mode. Use status, diff, log, show or branch listing."));
            }
            if signal.map(|s| s.is_aborted()).unwrap_or(false) {
                return Err("Operation aborted".into());
            }
            let cwd = self.cwd.clone();
            let action_for_err = action.clone();
            let fut = dispatch(&cwd, &args, &action);
            let result = tokio::select! {
                r = fut => r,
                _ = async {
                    match signal {
                        Some(sig) => sig.cancelled().await,
                        None => std::future::pending::<()>().await,
                    }
                } => Err("Operation aborted".into()),
            };
            let out = result.map_err(|e| {
                if e.starts_with("Could not run git") && !cwd.exists() {
                    format!("Working directory does not exist: {} ({action_for_err})", cwd.display())
                } else {
                    e
                }
            })?;
            let truncation = truncate_head(&out, TruncationOptions::default());
            let mut text = truncation.content.clone();
            if truncation.truncated {
                text.push_str(&format!(
                    "\n\n[Output truncated at {}. Narrow the request with path, ref or limit to see more.]",
                    format_size(DEFAULT_MAX_BYTES)
                ));
            }
            Ok(AgentToolResult::text(text).with_details(json!({
                "action": action,
                "read_only": is_read_only,
                "truncated": truncation.truncated,
            })))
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

    fn git_available() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn init_repo() -> Option<PathBuf> {
        if !git_available() {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("zwork-git-tool-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
            vec!["config", "commit.gpgsign", "false"],
        ] {
            let st = std::process::Command::new("git").current_dir(&dir).args(&args).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
            assert!(st.success(), "git {args:?}");
        }
        Some(dir)
    }

    #[tokio::test]
    async fn an_option_is_not_taken_as_a_branch_or_commit() {
        let Some(dir) = init_repo() else { return };
        let tool = GitTool::new(&dir).read_only_only(true);
        for action in ["diff", "log", "show"] {
            let r = tool.execute("1", json!({ "action": action, "ref": "--output=stolen.txt" }), None, noop()).await;
            assert!(r.unwrap_err().contains("not a branch or commit"), "{action}");
        }
        assert!(!dir.join("stolen.txt").exists());
        let r = GitTool::new(&dir).execute("2", json!({ "action": "branch", "branch": "--discard-changes" }), None, noop()).await;
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stage_commit_status_diff_log_show_and_branch() {
        let Some(dir) = init_repo() else { return };
        std::fs::write(dir.join("hello.txt"), "one\n").unwrap();
        let tool = GitTool::new(&dir);

        let add = tool.execute("1", json!({ "action": "add", "files": ["hello.txt"] }), None, noop()).await.unwrap();
        assert_eq!(add.text_content(), "Staged 1 path(s): hello.txt.");
        let commit = tool.execute("2", json!({ "action": "commit", "message": "Add hello" }), None, noop()).await.unwrap();
        assert!(commit.text_content().contains("Add hello") || commit.text_content().contains("main"), "{}", commit.text_content());

        let status = tool.execute("3", json!({ "action": "status" }), None, noop()).await.unwrap().text_content();
        assert!(status.contains("## main"), "{status}");

        std::fs::write(dir.join("hello.txt"), "one\ntwo\n").unwrap();
        let diff = tool.execute("4", json!({ "action": "diff", "path": "hello.txt" }), None, noop()).await.unwrap().text_content();
        assert!(diff.contains("+two"), "{diff}");
        let status = tool.execute("5", json!({ "action": "status" }), None, noop()).await.unwrap().text_content();
        assert!(status.contains("M hello.txt"), "{status}");
        let stat = tool.execute("6", json!({ "action": "diff", "stat_only": true }), None, noop()).await.unwrap().text_content();
        assert!(stat.contains("hello.txt | 1 +") || stat.contains("hello.txt"), "{stat}");

        let log = tool.execute("7", json!({ "action": "log" }), None, noop()).await.unwrap().text_content();
        assert!(log.contains("Add hello"), "{log}");
        let show = tool.execute("8", json!({ "action": "show" }), None, noop()).await.unwrap().text_content();
        assert!(show.contains("+one"), "{show}");

        let branches = tool.execute("9", json!({ "action": "branch" }), None, noop()).await.unwrap().text_content();
        assert!(branches.contains("main"), "{branches}");
        let created = tool.execute("10", json!({ "action": "branch", "branch": "feature/x", "create": true }), None, noop()).await.unwrap().text_content();
        assert!(created.to_lowercase().contains("feature/x"), "{created}");
        let now = tool.execute("11", json!({ "action": "status" }), None, noop()).await.unwrap().text_content();
        assert!(now.contains("feature/x"), "{now}");

        // Plan mode / read-only: listing branches works, committing does not.
        let ro = GitTool::new(&dir).read_only_only(true);
        assert!(ro.execute("12", json!({ "action": "branch" }), None, noop()).await.is_ok());
        let err = ro.execute("13", json!({ "action": "commit", "message": "nope" }), None, noop()).await.unwrap_err();
        assert!(err.contains("plan mode"), "{err}");

        // A bad ref comes back as a readable error.
        let err = tool.execute("14", json!({ "action": "show", "ref": "no-such-ref" }), None, noop()).await.unwrap_err();
        assert!(err.starts_with("git show failed"), "{err}");
        let err = tool.execute("15", json!({ "action": "add" }), None, noop()).await.unwrap_err();
        assert!(err.contains("files"), "{err}");
        let err = tool.execute("16", json!({ "action": "push" }), None, noop()).await.unwrap_err();
        assert!(err.contains("Unknown git action"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
