//! "Ask before changes": does a tool call change the user's own files?
//!
//! zWork's home (workspace, uploads, outputs, scratch) and the temp dirs are
//! the agent's to use freely. Everything else on disk belongs to the user, so
//! in Ask mode a write, edit, copy, move or delete that lands there goes
//! through the approval gate. Shell commands are judged by their file verbs
//! and redirects, following variables, loops, `cd`, `xargs`, `find -exec` and
//! nested shells; the code a command runs is read by `script_guard`.
//!
//! It guesses from the words and is not a sandbox: a program that changes
//! files on its own isn't caught, which is why the Ask-mode prompt also tells
//! the model to save through these commands.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::harness::tools::path_utils::resolve_to_cwd;

use super::script_guard::user_file_changed_by_code;

/// Roots the agent may change without asking.
fn agent_roots() -> Vec<PathBuf> {
    let mut roots = vec![crate::paths::home_dir(), std::env::temp_dir()];
    roots.extend(["/tmp", "/private/tmp", "/var/folders", "/private/var/folders", "/dev"].map(PathBuf::from));
    let canonical: Vec<PathBuf> = roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
    roots.extend(canonical);
    roots
}

fn is_users(path: &Path, roots: &[PathBuf]) -> bool {
    !roots.iter().any(|r| path.starts_with(r))
}

/// Whose place a path is.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Users(PathBuf),
    Ours,
    /// A variable or expression that can't be followed.
    Unknown,
}

/// Something of the user's that a step would change.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    /// Deleted or moved away, not only written.
    pub removes: bool,
}

impl Change {
    /// The question's words: what happens, to what, in which folder, then the
    /// full path on its own line.
    pub fn describe(&self) -> String {
        let home = dirs::home_dir().unwrap_or_default();
        let folder = |p: &Path| match p.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "your home folder".to_string(),
            Ok(rest) => format!("your {} folder", rest.display()),
            Err(_) => p.display().to_string(),
        };
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let parent = self.path.parent().unwrap_or(&self.path);
        let does = if self.removes { "Delete or move" } else { "Save or change" };
        // `*.png`, `$f`: many files, or a name only the command knows.
        let what = if name.contains(['*', '?', '$', '{', '`']) {
            format!("files in {}", folder(parent))
        } else if parent == home || self.path == home {
            format!("files in {}", folder(&self.path))
        } else if self.path.is_dir() && !self.removes {
            format!("files in {}", folder(&self.path))
        } else {
            format!("\u{201c}{name}\u{201d} in {}", folder(parent))
        };
        format!("{does} {what}\n{}", self.path.display())
    }
}

/// The user-owned file a `write`/`edit` of `path` would change, if any.
pub fn user_file_written(path: &str, cwd: &Path) -> Option<Change> {
    match Guard::new(cwd).place(path) {
        Place::Users(path) => Some(Change { path, removes: false }),
        _ => None,
    }
}

/// The first user-owned path a shell command would change, if any.
pub fn user_file_changed_by(command: &str, cwd: &Path) -> Option<Change> {
    Guard::new(cwd).run(command)
}

/// A heredoc body is a script's text: `if a > b` in Python is no redirect. A
/// body fed to a shell really is commands, so that one stays.
fn without_script_bodies(command: &str) -> String {
    let start = regex::Regex::new(r#"(?:^|[^<])<<-?\s*['"]?(\w+)"#).unwrap();
    let mut kept = String::new();
    let mut end: Option<String> = None;
    for line in command.lines() {
        if let Some(e) = &end {
            if line.trim() == e {
                end = None;
            }
            continue;
        }
        kept.push_str(line);
        kept.push('\n');
        if !matches!(line.split_whitespace().next(), Some("sh" | "bash" | "zsh")) {
            end = start.captures(line).map(|c| c[1].to_string());
        }
    }
    kept
}

pub struct Guard {
    roots: Vec<PathBuf>,
    cwd: PathBuf,
    vars: HashMap<String, Place>,
    windows: bool,
    /// How many shells or script files deep this one is.
    depth: usize,
}

impl Guard {
    fn new(cwd: &Path) -> Self {
        Self { roots: agent_roots(), cwd: cwd.to_path_buf(), vars: HashMap::new(), windows: cfg!(windows), depth: 0 }
    }

    fn judge(&self, path: PathBuf) -> Place {
        if is_users(&path, &self.roots) { Place::Users(path) } else { Place::Ours }
    }

    /// Whose place `path` is, as written in a command or in code.
    pub fn place(&self, path: &str) -> Place {
        static VAR: OnceLock<Regex> = OnceLock::new();
        static HOME: OnceLock<Regex> = OnceLock::new();
        static DRIVE: OnceLock<Regex> = OnceLock::new();
        let home = HOME.get_or_init(|| Regex::new(r"^(?i:\$\{?HOME\}?|\$env:USERPROFILE|\$env:HOME|%USERPROFILE%)(/|\\|$)").unwrap());
        let var = VAR.get_or_init(|| Regex::new(r"^\$(?:env:)?(?:\{(\w+)[^}]*\}|(\w+))(?:\.\w+)?").unwrap());
        let mut s = home.replace(path.trim(), "~$1").into_owned();
        if self.windows {
            s = s.replace('\\', "/");
        }
        if let Some(c) = var.captures(&s) {
            let name = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
            let rest = s[c.get(0).unwrap().end()..].trim_start_matches(['/', '\\']);
            return match name.to_ascii_uppercase().as_str() {
                "PWD" => self.judge(self.cwd.join(rest)),
                "TMPDIR" | "TEMP" | "TMP" => Place::Ours,
                _ => match self.vars.get(name) {
                    Some(Place::Users(p)) if !rest.is_empty() => self.judge(p.join(rest)),
                    Some(known) => known.clone(),
                    None => Place::Unknown,
                },
            };
        }
        if s.is_empty() || s.starts_with(['$', '`']) {
            return Place::Unknown;
        }
        // A Windows path read on another system (only the tests do this).
        let drive = DRIVE.get_or_init(|| Regex::new(r"^[A-Za-z]:/").unwrap());
        if self.windows && !cfg!(windows) && drive.is_match(&s) {
            return Place::Users(PathBuf::from(s));
        }
        self.judge(resolve_to_cwd(&s, &self.cwd))
    }

    /// The first of the user's own places this text names, for a change whose
    /// target can't be followed.
    pub fn mentioned_in(&self, text: &str) -> Option<PathBuf> {
        static PATHS: OnceLock<Regex> = OnceLock::new();
        static HOMES: OnceLock<Regex> = OnceLock::new();
        let paths = PATHS.get_or_init(|| {
            Regex::new(
                r#"(?i)(?:^|[\s'"`(=,\[{])((?:~[/\\]|\$\{?HOME\}?|\$env:USERPROFILE|%USERPROFILE%|/Users/|/home/|/Volumes/|/media/|/mnt/|[a-z]:[/\\])[^\s'"`,;)]*|~(?:$|[\s'"`,;)]))"#,
            )
            .unwrap()
        });
        let homes = HOMES.get_or_init(|| {
            Regex::new(r#"Path\.home\(\)|homedir\(\)|Dir\.home|['"]USERPROFILE['"]|['"]HOME['"]|GetFolderPath|(?i:\bpath to (?:desktop|documents|downloads|home|pictures|music|movies))"#).unwrap()
        });
        if let Place::Users(p) = self.judge(self.cwd.clone()) {
            return Some(p);
        }
        for c in paths.captures_iter(text) {
            // The script being run isn't what it changes.
            if is_code(&c[1]) {
                continue;
            }
            if let Place::Users(p) = self.place(c[1].trim_end_matches(|c: char| c.is_whitespace() || "'\"`,;)".contains(c))) {
                return Some(p);
            }
        }
        homes.is_match(text).then(dirs::home_dir).flatten()
    }

    /// The same question for a command inside this one.
    pub fn changed_by(&self, command: &str) -> Option<Change> {
        if self.depth > 3 {
            return None;
        }
        let inner = Self {
            roots: self.roots.clone(),
            cwd: self.cwd.clone(),
            vars: self.vars.clone(),
            windows: self.windows,
            depth: self.depth + 1,
        };
        inner.run(command)
    }

    /// The first of the user's places among several values, for a loop or an
    /// assignment.
    fn any_place(&self, values: &[&str]) -> Place {
        let places: Vec<Place> = values.iter().filter(|v| !v.starts_with('-')).map(|v| self.place(v)).collect();
        let users = places.iter().find(|p| matches!(p, Place::Users(_)));
        users.cloned().unwrap_or(if places.is_empty() || places.contains(&Place::Unknown) { Place::Unknown } else { Place::Ours })
    }

    fn run(mut self, command: &str) -> Option<Change> {
        for segment in segments(&without_script_bodies(command), self.windows) {
            // Output thrown away (`2>/dev/null`, PowerShell's `$null`, cmd's `NUL`).
            let discard = |t: &str| matches!(t.to_ascii_lowercase().as_str(), "/dev/null" | "$null" | "nul");
            for target in segment.iter().filter(|t| t.redirect && !discard(&t.text)) {
                if let Place::Users(path) = self.place(&target.text) {
                    return Some(Change { path, removes: false });
                }
            }
            let words: Vec<&str> = segment.iter().filter(|t| !t.redirect).map(|t| t.text.as_str()).collect();
            let block = |w: &&str| matches!(*w, "{" | "}" | "%{" | "do" | "then" | "else" | "done" | "fi");
            for part in words.split(block) {
                if let Some(p) = self.step(part, command) {
                    return Some(p);
                }
            }
        }
        None
    }

    /// One simple command: a verb and its words.
    fn step(&mut self, words: &[&str], command: &str) -> Option<Change> {
        // `for f in a b`, `foreach ($f in a)`, `$f = a`
        let words = match words {
            ["for" | "foreach", rest @ ..] => rest,
            _ => words,
        };
        if let [name, "in" | "=", values @ ..] = words {
            self.vars.insert(name.trim_start_matches('$').to_string(), self.any_place(values));
        }
        for w in words {
            let Some((name, value)) = w.split_once('=').filter(|(n, _)| n.trim_start_matches('$').chars().all(|c| c.is_alphanumeric() || c == '_')) else {
                break;
            };
            let place = if value.contains("mktemp") { Place::Ours } else { self.place(value) };
            self.vars.insert(name.trim_start_matches('$').to_string(), place);
        }

        let words = skip_prefixes(words);
        let (verb, rest) = words.split_first()?;
        let program = |w: &str| {
            let name = w.trim_start_matches('{').rsplit(['/', '\\']).next().unwrap_or(w).to_ascii_lowercase();
            name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
        };
        let verb_path = *verb;
        let verb = program(verb);
        // cmd's `/q`, `/s`: a flag, not a folder.
        let is_flag = |a: &str| a.starts_with('-') || (self.windows && a.len() <= 4 && a.starts_with('/'));
        let flags: Vec<&str> = rest.iter().copied().filter(|a| is_flag(a)).collect();
        let args: Vec<&str> = rest.iter().copied().filter(|a| !is_flag(a) && *a != "}").collect();
        let after = |names: &[&str]| {
            rest.iter().enumerate().find_map(|(i, a)| {
                let (flag, value) = a.split_once(['=', ':']).unwrap_or((a, ""));
                let hit = names.contains(&flag) || names.contains(&flag.to_ascii_lowercase().as_str());
                hit.then(|| if value.is_empty() { rest.get(i + 1).copied() } else { Some(value) }).flatten()
            })
        };

        if let Some(p) = self.code_run_by(verb_path, words, command, &program) {
            return Some(p);
        }

        let (targets, removes): (Vec<&str>, bool) = match verb.as_str() {
            "cd" | "chdir" | "pushd" | "set-location" | "sl" => {
                match self.place(args.first().copied().unwrap_or("~")) {
                    Place::Users(p) => self.cwd = p,
                    Place::Ours => self.cwd = resolve_to_cwd(args.first().copied().unwrap_or("."), &self.cwd),
                    Place::Unknown => {}
                }
                return None;
            }
            // A shell inside this one.
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "cmd" | "powershell" | "pwsh" | "eval" | "invoke-expression" | "iex" => {
                return match args.first() {
                    Some(inner) if verb == "cmd" || verb == "eval" || inner.contains(char::is_whitespace) => self.changed_by(&args.join(" ")),
                    _ => None,
                };
            }
            "rm" | "rmdir" | "unlink" | "shred" | "trash" | "mv" | "remove-item" | "ri" | "rd" | "del" | "erase" | "move-item" | "mi"
            | "move" | "rename-item" | "rni" | "ren" | "clear-content" | "clc" => {
                // Nothing named: what to delete comes down the pipe.
                (if args.is_empty() { vec!["$"] } else { args }, true)
            }
            "touch" | "mkdir" | "ln" | "truncate" | "tee" | "ni" | "md" => (args, false),
            "new-item" | "set-content" | "add-content" | "out-file" | "tee-object" | "export-csv" => {
                (after(&["-path", "-literalpath", "-filepath"]).or(args.first().copied()).into_iter().collect(), false)
            }
            "chmod" | "chown" | "chgrp" => (args.into_iter().skip(1).collect(), false),
            "rsync" if flags.contains(&"--remove-source-files") => (args, true),
            "zip" if flags.iter().any(|f| !f.starts_with("--") && f.contains('m')) => (args, true),
            "tar" if flags.contains(&"--remove-files") => (args, true),
            "robocopy" => (args.into_iter().skip(1).take(1).collect(), false),
            "cp" | "ditto" | "install" | "rsync" | "copy-item" | "cpi" | "copy" | "xcopy" => {
                let named = after(&["-t", "--target-directory", "-destination", "-dest"]);
                (named.or(args.last().copied()).into_iter().collect(), false)
            }
            "sed" | "perl" if flags.iter().any(|f| f.starts_with("-i") || f.starts_with("-pi")) => (args.into_iter().skip(1).collect(), false),
            "find" => {
                let runs = rest.iter().position(|a| matches!(*a, "-exec" | "-execdir" | "-ok" | "-okdir"));
                let changes = rest.contains(&"-delete")
                    || runs.is_some_and(|i| rest[i + 1..].iter().any(|w| removes_files(&program(w)) || w.contains("rm ") || w.contains("mv ")));
                if !changes {
                    return None;
                }
                let from = rest.iter().position(|a| a.starts_with(['-', '!'])).unwrap_or(rest.len());
                (if from == 0 { vec!["."] } else { rest[..from].to_vec() }, true)
            }
            "xargs" | "parallel" if args.iter().any(|a| removes_files(&program(a)) || a.contains("rm ") || a.contains("mv ")) => (vec!["$"], true),
            "tar" | "unzip" | "7z" => (after(&["-C", "--directory", "-d"]).into_iter().collect(), false),
            "ls" | "grep" | "egrep" | "rg" | "ps" => return None,
            _ => (after(&["-o", "-O", "--output", "--outdir", "--output-document", "--directory-prefix", "-outfile"]).into_iter().collect(), false),
        };
        // Moving something in only saves it there; moving it out takes it away.
        let moves = matches!(verb.as_str(), "mv" | "move-item" | "mi" | "move");
        let into = after(&["-t", "--target-directory", "-destination", "-dest"]).or(targets.last().copied().filter(|_| targets.len() > 1));
        for target in targets {
            let removes = removes && !(moves && Some(target) == into);
            match self.place(target) {
                Place::Users(path) => return Some(Change { path, removes }),
                Place::Unknown if removes => {
                    if let Some(path) = self.mentioned_in(command) {
                        return Some(Change { path, removes });
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Code this command runs: inline (`python3 -c`, a heredoc) or a script file.
    fn code_run_by(&self, verb: &str, words: &[&str], command: &str, program: &dyn Fn(&str) -> String) -> Option<Change> {
        static RUNS: OnceLock<Regex> = OnceLock::new();
        let runs = RUNS.get_or_init(|| Regex::new(r"^(?:python[\d.]*w?|py|uv|node|bun|deno|ruby|perl|php)$").unwrap());
        let reads = |w: &str| {
            let path = resolve_to_cwd(w, &self.cwd);
            let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 1_000_000);
            small.then(|| std::fs::read_to_string(&path).ok()).flatten()
        };
        let starts_shell = matches!(program(verb).as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh" | "source" | "." | "powershell" | "pwsh" | "&");
        if starts_shell || is_shell(verb) {
            if let Some(p) = words.iter().filter(|w| is_shell(w)).filter_map(|w| reads(w)).find_map(|text| self.changed_by(&text)) {
                return Some(p);
            }
        }
        if !is_code(verb) && !words.iter().any(|w| runs.is_match(&program(w))) {
            return None;
        }
        let file = words.iter().filter(|w| is_code(w)).find_map(|w| reads(w)).unwrap_or_default();
        user_file_changed_by_code(&format!("{command}\n{file}"), self)
    }
}

fn has_ending(file: &str, endings: &[&str]) -> bool {
    file.rsplit_once('.').is_some_and(|(_, e)| endings.contains(&e.to_ascii_lowercase().as_str()))
}

fn is_code(file: &str) -> bool {
    has_ending(file, &["py", "js", "mjs", "cjs", "ts", "rb", "pl", "php"])
}

fn is_shell(file: &str) -> bool {
    has_ending(file, &["sh", "ps1"])
}

fn removes_files(program: &str) -> bool {
    matches!(program, "rm" | "rmdir" | "unlink" | "shred" | "trash" | "mv" | "remove-item" | "ri" | "del")
}

/// Past `sudo`, `timeout 60`, `VAR=x` and the like, to the program itself.
fn skip_prefixes<'a>(words: &'a [&'a str]) -> &'a [&'a str] {
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let assignment = w.contains('=') && !w.starts_with('-') && !w.starts_with('=');
        if assignment || matches!(w, "sudo" | "env" | "command" | "nohup" | "time" | "exec" | "if" | "elif" | "while" | "until" | "!" | "nice" | "caffeinate") {
            i += 1;
        } else if w == "timeout" {
            i += 1;
            while words.get(i).is_some_and(|w| w.starts_with('-')) {
                i += 1;
            }
            i += 1;
        } else {
            break;
        }
    }
    &words[i.min(words.len())..]
}

struct Token {
    text: String,
    redirect: bool,
}

/// Split a command into `;`/`&&`/`|`-separated segments of words, marking
/// output-redirect targets. Quotes group words; fd dups (`2>&1`) are ignored.
fn segments(command: &str, windows: bool) -> Vec<Vec<Token>> {
    let mut out = vec![Vec::new()];
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut redirect_next = false;
    let mut chars = command.chars().peekable();

    fn flush(out: &mut Vec<Vec<Token>>, word: &mut String, redirect_next: &mut bool) {
        if !word.is_empty() {
            out.last_mut().unwrap().push(Token { text: std::mem::take(word), redirect: *redirect_next });
            *redirect_next = false;
        }
    }

    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            // PowerShell paths use `\` as the separator, not an escape.
            (None, '\\') if !windows => word.extend(chars.next()),
            (None, ' ' | '\t') => flush(&mut out, &mut word, &mut redirect_next),
            (None, ';' | '&' | '|' | '\n' | '(' | ')') => {
                flush(&mut out, &mut word, &mut redirect_next);
                out.push(Vec::new());
            }
            (None, '>') => {
                // `2>` / `&>`: the fd digits aren't a word.
                if word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                } else {
                    flush(&mut out, &mut word, &mut redirect_next);
                }
                if chars.peek() == Some(&'>') {
                    chars.next();
                }
                if chars.peek() == Some(&'&') {
                    chars.next();
                    while chars.peek().is_some_and(|d| d.is_ascii_digit() || *d == '-') {
                        chars.next();
                    }
                    continue;
                }
                redirect_next = true;
            }
            (None, c) => word.push(c),
        }
    }
    flush(&mut out, &mut word, &mut redirect_next);
    out.retain(|s| !s.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_home() -> PathBuf {
        dirs::home_dir().unwrap()
    }

    fn zwork() -> PathBuf {
        crate::paths::workspace_root()
    }

    fn changes(cmd: &str) -> bool {
        user_file_changed_by(cmd, &zwork()).is_some()
    }

    #[test]
    fn agent_space_is_free() {
        assert!(user_file_written("outputs/report.md", &zwork()).is_none());
        #[cfg(unix)]
        assert!(user_file_written("/tmp/x.csv", &zwork()).is_none());
        assert!(!changes("python3 build.py > outputs/log.txt 2>&1"));
        assert!(!changes("cp ~/Documents/data.csv scratch/"));
        assert!(!changes("rm -f scratch/tmp.json && mv a.xlsx outputs/"));
        assert!(!changes("ls ~/Documents | head"));
    }

    #[test]
    fn user_files_are_caught() {
        let docs = user_home().join("Documents/budget.xlsx");
        assert_eq!(user_file_written("~/Documents/budget.xlsx", &zwork()).map(|c| c.path), Some(docs));
        assert!(user_file_written("$HOME/Documents/budget.xlsx", &zwork()).is_some());
        assert!(user_file_written("budget.xlsx", &user_home()).is_some());
        assert!(changes("cp outputs/Q3.xlsx ~/Downloads/"));
        assert!(changes("cp outputs/Q3.xlsx \"$HOME/Downloads/Q3 final.xlsx\""));
        assert!(changes("mv ~/Desktop/a.pdf outputs/"));
        assert!(changes("echo hi >> ~/notes.txt"));
        assert!(changes("cd ~/Documents && rm old.docx"));
        assert!(changes("sed -i '' 's/a/b/' ~/Documents/list.txt"));
        assert!(changes("sudo touch /etc/hosts"));
    }

    #[test]
    fn the_question_says_what_happens_and_where() {
        let says = |cmd: &str| user_file_changed_by(cmd, &zwork()).unwrap().describe().lines().next().unwrap().to_string();
        assert_eq!(says("rm -rf ~/Documents/Photos"), "Delete or move \u{201c}Photos\u{201d} in your Documents folder");
        assert_eq!(says("cp outputs/a.docx ~/Documents/a.docx"), "Save or change \u{201c}a.docx\u{201d} in your Documents folder");
        assert_eq!(says("mv outputs/a.docx ~/Documents/"), "Save or change files in your Documents folder");
        assert_eq!(says("mv ~/Documents/a.docx outputs/"), "Delete or move \u{201c}a.docx\u{201d} in your Documents folder");
        assert_eq!(says("for f in ~/Desktop/*.png; do rm \"$f\"; done"), "Delete or move files in your Desktop folder");
        assert_eq!(says("rm -rf ~/Desktop"), "Delete or move files in your Desktop folder");
        assert_eq!(says("find ~ -name '*.tmp' -delete"), "Delete or move files in your home folder");
        assert_eq!(
            says("python3 -c \"import shutil,os; shutil.rmtree(os.path.expanduser('~/Documents/2024/Photos'))\""),
            format!("Delete or move \u{201c}Photos\u{201d} in your {} folder", Path::new("Documents").join("2024").display())
        );
        let full = user_file_written("~/Documents/a.txt", &zwork()).unwrap().describe();
        assert_eq!(full.lines().nth(1).unwrap(), user_home().join("Documents").join("a.txt").display().to_string());
    }

    #[test]
    fn deletes_hidden_in_loops_and_pipes_are_caught() {
        for cmd in [
            "for f in ~/Desktop/*.png; do rm \"$f\"; done",
            "for f in ~/Desktop/*; do\n  if [ -f \"$f\" ]; then rm \"$f\"; fi\ndone",
            "dir=~/Desktop; rm \"$dir\"/*.tmp",
            "DIR=\"$HOME/Documents\"\nOLD=\"$DIR/old\"\nrm -f \"$OLD\"/a.docx",
            "find ~/Desktop -name '*.png' -exec rm {} +",
            "find ~/Desktop -name '*.png' | xargs rm",
            "find ~/Desktop -name '*.png' -print0 | xargs -0 -I{} mv {} outputs/",
            "find ~/Downloads -type f | while read -r f; do rm \"$f\"; done",
            "while IFS= read -r f; do mv \"$f\" \"${f%.jpeg}.jpg\"; done < <(ls ~/Pictures/*.jpeg)",
            "cd ~/Desktop && for f in *; do mv \"$f\" \"old-$f\"; done",
            "rm \"$(ls -t ~/Downloads/*.pdf | tail -1)\"",
            "files=(~/Desktop/*.png); rm \"${files[@]}\"",
            "bash -c 'rm ~/Documents/a.docx'",
            "timeout 60 rm ~/Documents/a.docx",
            "zip -m outputs/photos.zip ~/Desktop/*.jpg",
            "curl -o ~/Downloads/budget.xlsx https://example.com/x",
            "pandoc notes.md -o ~/Documents/notes.docx",
            "unzip -o a.zip -d ~/Documents",
            "cp -t ~/Documents outputs/a.docx",
        ] {
            assert!(changes(cmd), "{cmd}");
        }
    }

    #[test]
    fn everyday_work_is_not_held() {
        for cmd in [
            "for f in ~/Documents/*.pdf; do pdftotext \"$f\" \"scratch/$(basename \"$f\").txt\"; done",
            "for f in outputs/*.tmp; do rm \"$f\"; done",
            "find . -name '*.pyc' -exec rm {} +",
            "find ~/Documents -name '*.docx' -exec ls -l {} +",
            "find ~/Documents -name '*.docx' | xargs grep -l budget",
            "tmp=$(mktemp -d); cp ~/Documents/a.xlsx \"$tmp/\"; rm -f \"$tmp/a.xlsx\"",
            "grep -o total ~/Documents/a.txt",
            "ls -lt ~/Downloads | head -5",
            "python3 -c \"print(sum(1 for _ in open('/home/me/Documents/a.csv')))\"",
            "python3 -c \"import pandas as pd; pd.read_excel('/home/me/Documents/a.xlsx').to_csv('outputs/a.csv')\"",
            "python3 - <<'EOF'\nimport openpyxl, os\nsrc = os.path.expanduser('~/Documents/budget.xlsx')\nwb = openpyxl.load_workbook(src)\nwb.save('outputs/budget.xlsx')\nos.remove('scratch/tmp.csv')\nEOF",
            "python3 - <<'EOF'\nimport pandas as pd\nfrom pathlib import Path\nsrc = Path.home() / 'Documents' / 'sales.xlsx'\ndf = pd.read_excel(src)\ndf = df.rename(columns={'a': 'b'})\nout = Path('outputs') / (src.stem + '-clean.xlsx')\ndf.to_excel(out)\nEOF",
            "python3 - <<'EOF'\nname = '~/Documents/a.txt'.replace('a', 'b')\nwith open('scratch/list.txt', 'w') as f:\n    f.write(name)\nEOF",
            "python3 - <<'EOF'\nimport os, shutil, tempfile\nsrc = '/home/me/Documents/a.docx'\ntmp = tempfile.mkdtemp()\nshutil.copy(src, tmp)\nos.rename('scratch/a.txt', 'scratch/b.txt')\nshutil.rmtree(tmp, ignore_errors=True)\nEOF",
            "node -e \"const fs=require('fs'); fs.writeFileSync('outputs/a.json', fs.readFileSync('/home/me/Documents/a.json'))\"",
            "bash -c 'ls ~/Documents'",
            "pip install openpyxl",
            "python3 -m http.server 8000",
        ] {
            assert_eq!(user_file_changed_by(cmd, &zwork()), None, "{cmd}");
        }
    }

    #[test]
    fn scripts_that_change_the_users_files_are_caught() {
        for cmd in [
            "python3 -c \"import shutil,os; shutil.rmtree(os.path.expanduser('~/Documents/Photos'))\"",
            "python3 -c \"import os; os.remove('/home/me/Documents/a.docx')\"",
            "python3 - <<'EOF'\nimport os\nfolder = os.path.expanduser('~/Desktop')\nfor name in os.listdir(folder):\n    if name.endswith('.tmp'):\n        os.remove(os.path.join(folder, name))\nEOF",
            "python3 - <<'EOF'\nfrom pathlib import Path\nfor p in (Path.home() / 'Downloads').glob('*.dmg'):\n    p.unlink()\nEOF",
            "python3 - <<'EOF'\nfrom pathlib import Path\nbase = Path.home() / 'Pictures'\nfor p in sorted(base.iterdir()):\n    p.rename(base / f'2026-{p.name}')\nEOF",
            "python3 - <<'EOF'\nimport openpyxl\npath = '/home/me/Documents/budget.xlsx'\nwb = openpyxl.load_workbook(path)\nwb.active['A1'] = 5\nwb.save(path)\nEOF",
            "python3 - <<'EOF'\nimport pandas as pd, os\nhome = os.path.expanduser('~')\ndf = pd.read_csv(home + '/Documents/a.csv')\ndf.to_csv(f'{home}/Documents/a.csv', index=False)\nEOF",
            "python3 - <<'EOF'\nwith open('/home/me/Documents/notes.txt', 'w') as f:\n    f.write('x')\nEOF",
            "python3 - <<'EOF'\nimport shutil\nshutil.copy('outputs/a.docx', '/home/me/Documents/a.docx')\nEOF",
            "python3 - <<'EOF'\nimport subprocess\nsubprocess.run(['rm', '-rf', '/home/me/Documents/Photos'])\nEOF",
            "python3 - <<'EOF'\nimport os\nos.system('rm -rf ~/Documents/Photos')\nEOF",
            "node -e \"require('fs').rmSync('/home/me/Documents',{recursive:true})\"",
            "node -e \"const os=require('os'),path=require('path'),fs=require('fs'); const d=path.join(os.homedir(),'Desktop'); for (const f of fs.readdirSync(d)) fs.unlinkSync(path.join(d,f))\"",
            "perl -e 'unlink glob \"~/Documents/*\"'",
            "ruby -e 'File.delete(\"/home/me/Documents/a.docx\")'",
            "cd ~/Desktop && python3 -c \"import os; os.remove('a.docx')\"",
        ] {
            assert!(changes(cmd), "{cmd}");
        }
    }

    #[test]
    fn a_script_file_is_read_before_it_runs() {
        let dir = std::env::temp_dir().join(format!("zwork-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, code: &str| {
            std::fs::write(dir.join(name), code).unwrap();
            dir.join(name).to_string_lossy().into_owned()
        };
        let clean = script("clean.py", "import os, sys\nfor n in os.listdir(sys.argv[1]):\n    os.remove(os.path.join(sys.argv[1], n))\n");
        assert!(changes(&format!("python3 {clean} ~/Desktop")));
        assert!(!changes(&format!("python3 {clean} scratch/old")));
        let own = script("own.py", "import shutil\nshutil.rmtree('/home/me/Documents/Photos')\n");
        assert!(changes(&format!("python3 {own}")));
        assert!(changes(&format!("uv run {own}")));
        let shell = script("tidy.sh", "#!/bin/bash\nfor f in ~/Desktop/*.png; do\n  rm \"$f\"\ndone\n");
        assert!(changes(&format!("bash {shell}")));
        assert!(changes(&format!("chmod +x {shell} && {shell}")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn windows_commands_are_understood() {
        let changes = |cmd: &str| {
            let mut guard = Guard::new(&zwork());
            guard.windows = true;
            guard.run(cmd)
        };
        for cmd in [
            r"Remove-Item C:\Users\me\Desktop\a.docx",
            r"remove-item -Path $env:USERPROFILE\Desktop\a.docx -Force",
            r"del C:\Users\me\Desktop\a.docx",
            r"del /q C:\Users\me\Desktop\*.*",
            r"Get-ChildItem $HOME\Desktop -Filter *.png | Remove-Item",
            r"Get-ChildItem $HOME\Desktop | ForEach-Object { Remove-Item $_.FullName }",
            r"foreach ($f in Get-ChildItem C:\Users\me\Desktop) { Remove-Item $f.FullName }",
            r"$files = Get-ChildItem C:\Users\me\Desktop; $files | Remove-Item",
            r"Move-Item C:\Users\me\Desktop\a.docx outputs",
            r"Rename-Item C:\Users\me\Desktop\a.docx b.docx",
            r"Copy-Item outputs\a.docx -Destination C:\Users\me\Documents -Force",
            r"copy outputs\a.docx C:\Users\me\Documents",
            r"Set-Content -Path $HOME\Documents\a.txt -Value 'hi'",
            r"'hi' | Out-File C:\Users\me\Documents\a.txt",
            r"cmd /c del C:\Users\me\Desktop\a.docx",
            r"powershell -Command 'Remove-Item C:\Users\me\Desktop\a.docx'",
            r"Invoke-WebRequest https://example.com/x -OutFile C:\Users\me\Downloads\x.xlsx",
            r"robocopy empty C:\Users\me\Desktop /MIR",
            r#"python -c "import os; os.remove(r'C:\Users\me\Desktop\a.docx')""#,
        ] {
            assert!(changes(cmd).is_some(), "{cmd}");
        }
        for cmd in [
            r"Get-ChildItem C:\Users\me\Documents -Recurse | Select-Object Name",
            r"Get-Content C:\Users\me\Documents\a.txt | Select-String total",
            r"Copy-Item C:\Users\me\Documents\a.docx scratch\",
            r"Remove-Item scratch\a.tmp",
            r"Set-Content -Path outputs\a.txt -Value 'saved from C:\Users\me'",
            r"python make.py --in C:\Users\me\Documents\a.xlsx",
        ] {
            assert_eq!(changes(cmd), None, "{cmd}");
        }
    }

    #[test]
    fn tokenizer_handles_quotes_and_fd_dups() {
        let segs = segments("echo 'a > b' 2>&1 | tee \"out file.txt\"; ls", false);
        assert_eq!(segs.len(), 3);
        assert!(segs.iter().flatten().all(|t| !t.redirect));
        assert_eq!(segs[1][1].text, "out file.txt");
        let segs = segments("cat x >out.txt", false);
        assert!(segs[0][2].redirect && segs[0][2].text == "out.txt");
    }
}
