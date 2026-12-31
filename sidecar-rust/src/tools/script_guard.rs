//! "Ask before changes" for scripts: does this Python, JavaScript, Ruby or
//! Perl code delete, move or save over one of the user's own files?
//!
//! It reads the code, it doesn't run it: names are followed from their
//! assignment to the call that uses them (`out = Path.home() / "Documents"`,
//! then `wb.save(out / "a.xlsx")`). A delete whose target can't be followed
//! counts when the code mentions any of the user's folders, because a needless
//! question costs a click and a missed one costs their files. This is a guess
//! from the words, not a sandbox.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use super::file_guard::{Change, Guard, Place};

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        fn $name() -> &'static Regex {
            static RE: OnceLock<Regex> = OnceLock::new();
            RE.get_or_init(|| Regex::new($pattern).unwrap())
        }
    };
}

// `name = value`, `const name = value`, `my $name = value`.
re!(assignment, r"^\s*(?:export\s+)?(?:const\s+|let\s+|var\s+|my\s+)?[$@%]?(\w+)\s*(?::[^=\n]+)?=\s*([^=\s>~].*)$");
// `for name in value`, `for (const name of value)`, `for i, name in enumerate(value)`.
re!(for_loop, r"\bfor(?:each)?\s*(?:await\s*)?\(?\s*(?:const\s+|let\s+|var\s+|my\s+)?(?:[$\w]+\s*,\s*)?\(?\$?(\w+)[^=\n]*?\s(?:in|of)\s+(.+)$");
// Calls whose first argument is what gets deleted or moved.
re!(
    deletes,
    r"(?:\bos\.(?:remove|unlink|rmdir|removedirs|rename|renames|replace|truncate)|\bshutil\.(?:rmtree|move)|\brmtree|\bsend2trash|\b(?:rm|unlink|rmdir|rename|truncate)Sync|\b(?:fs|fsp|promises)\.(?:rm|unlink|rmdir|rename|truncate)|\brimraf|\bDeno\.(?:remove|rename)(?:Sync)?|\bFile\.(?:delete|unlink|rename|truncate)|\bFileUtils\.(?:rm\w*|mv|move|remove\w*)|\bDir\.(?:delete|rmdir|unlink))\s*\("
);
// Perl's own `unlink glob "..."`, and a delete program started from code.
re!(loose_deletes, r#"\b(?:unlink|rmtree|remove_tree)\s+[$@"'\w]|[\[(]\s*['"](?:rm|rmdir|mv|unlink|shred|trash|del)['"]\s*,"#);
// `path.unlink()`, `path.rename(new)`.
re!(path_deletes, r"\.(unlink|rmdir|rename|rmtree)\s*\(");
// Calls whose first argument is where something gets saved.
re!(
    saves,
    r"(?:\.(?:save|save_as|to_excel|to_csv|to_json|to_parquet|to_html|savefig|write_image|extractall)|\bExcelWriter|\b(?:write|append)File(?:Sync)?|\bcreateWriteStream|\bimwrite|\bos\.(?:makedirs|mkdir)|\bmkdirSync|\bFile\.write)\s*\("
);
// `open(path, "w")`: only the modes that change the file.
re!(opens, r"\bopen\s*\(");
re!(write_mode, r#"^(?:mode\s*=\s*)?['"](?:[rbt]*[wax]|r[bt]*\+)"#);
// Calls whose second argument is where something gets saved.
re!(copies, r"(?:\bshutil\.copy\w*|\bcopyFile(?:Sync)?|\bcpSync|\bFileUtils\.(?:cp\w*|copy\w*))\s*\(");
// `path.write_text(...)`.
re!(path_saves, r"\.(?:write_text|write_bytes|touch|mkdir)\s*\(");
// A shell command inside code.
re!(shell_calls, r"\b(?:os\.system|os\.popen|subprocess\.\w+|execSync|exec|system)\s*\(");
re!(home_call, r#"^(?:pathlib\.)?(?:Path\.home\(\)|(?:os\.)?homedir\(\)|Dir\.home\b|(?:os\.environ|ENV|\$ENV|process\.env|os\.getenv)[\[({.]+(?:get\()?\s*['"]?(?:HOME|USERPROFILE)['"]?[\])}]*)"#);
re!(string_literal, r#"^[rbfuRBFU]{0,2}("""|'''|"|'|`)"#);
re!(any_literal, r#"['"]([^'"]*)['"]"#);
re!(keyword, r"^\w+\s*=\s*([^=])");
re!(name_first, r"^[$@]?(\w+)((?:\.\w+)*)\s*(\()?");
// `with open(path) as f`, `with tempfile.TemporaryDirectory() as tmp`.
re!(with_as, r"\bwith\s+(.+?)\s+as\s+\(?(\w+)");
re!(temporary, r"\b(?:tempfile\.|mkdtemp|mkstemp|tmpdir\(|TemporaryDirectory|NamedTemporaryFile|gettempdir)");
re!(own_name, r"(?i)^(?:te?mp|lock|cache)|_(?:te?mp|lock|cache)$|(?:te?mp|lock|cache)_?(?:dir|file|path)$");
// A bare file name says nothing about the folder it ends up in.
re!(only_a_name, r"\.(?:stem|name|suffix|basename|splitext|extname)\b");

/// The arguments of the call whose `(` ends at `start`.
fn arguments(text: &str, start: usize) -> Vec<String> {
    let (mut out, mut arg, mut depth) = (Vec::new(), String::new(), 0usize);
    let mut quote: Option<char> = None;
    for c in text[start..].chars().take(2000) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') if depth == 0 => break,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(std::mem::take(&mut arg));
                continue;
            }
            _ => {}
        }
        arg.push(c);
    }
    out.push(arg);
    out.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// The expression just before a `.method(` that starts at `end`.
fn receiver(text: &str, end: usize) -> &str {
    let mut depth = 0usize;
    let mut start = end;
    for (i, c) in text[..end].char_indices().rev() {
        match c {
            ')' | ']' => depth += 1,
            '(' | '[' if depth == 0 => break,
            '(' | '[' => depth -= 1,
            _ if depth > 0 => {}
            c if c.is_alphanumeric() || matches!(c, '_' | '.' | '$') => {}
            _ => break,
        }
        start = i;
    }
    &text[start..end]
}

struct Script<'a> {
    guard: &'a Guard,
    names: HashMap<String, Place>,
}

impl Script<'_> {
    /// Where an expression points: paths are built from the left, so its first
    /// literal or name decides.
    fn place(&self, expr: &str, depth: usize) -> Place {
        let e = expr.trim().trim_start_matches(['(', '[', '*', '&']).trim_start();
        // `filename=out` in a call.
        let e = keyword().captures(e).map_or(e, |c| &e[c.get(1).unwrap().start()..]);
        if depth > 6 || e.is_empty() {
            return Place::Unknown;
        }
        if temporary().is_match(e.split(',').next().unwrap_or(e)) {
            return Place::Ours;
        }
        if let Some(home) = home_call().find(e) {
            // `Path.home() / "Documents" / "a.xlsx"`.
            let rest: Vec<&str> = any_literal().captures_iter(&e[home.end()..]).map(|c| c.get(1).unwrap().as_str().trim_matches('/')).collect();
            return self.guard.place(&format!("~/{}", rest.join("/")));
        }
        if let Some(open) = string_literal().captures(e) {
            let quote = open.get(1).unwrap().as_str();
            let body = &e[open.get(0).unwrap().end()..];
            let body = body.find(quote).map_or(body, |i| &body[..i]);
            // f"{base}/a.xlsx", `${base}/a.xlsx`, "#{base}/a.xlsx"
            if let Some(inner) = body.trim_start_matches(['$', '#']).strip_prefix('{') {
                return self.place(inner.split('}').next().unwrap_or(""), depth + 1);
            }
            return self.guard.place(body);
        }
        let Some(c) = name_first().captures(e) else { return Place::Unknown };
        if only_a_name().is_match(e.split(['(', '+', ',']).next().unwrap_or(e)) {
            return Place::Unknown;
        }
        if let Some(known) = self.names.get(&c[1]) {
            return known.clone();
        }
        match c.get(3) {
            Some(paren) => match arguments(e, paren.end()).first() {
                Some(first) => self.place(first, depth + 1),
                None => Place::Unknown,
            },
            // A name from elsewhere that says it's the script's own.
            None if own_name().is_match(&c[1]) => Place::Ours,
            None => Place::Unknown,
        }
    }

    fn read_names(&mut self, text: &str) {
        for line in text.split(['\n', ';']) {
            let line = line.trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
            for (re, name, value) in [(for_loop(), 1, 2), (with_as(), 2, 1), (assignment(), 1, 2)] {
                if let Some(c) = re.captures(line) {
                    let place = self.place(&c[value], 0);
                    // Keep the user's place when a name is reused for both.
                    if !matches!((self.names.get(&c[name]), &place), (Some(Place::Users(_)), Place::Ours | Place::Unknown)) {
                        self.names.insert(c[name].to_string(), place);
                    }
                }
            }
        }
    }
}

/// The user's file or folder this code would change, if any. `text` is the
/// command with the code in it, or the script file it runs.
pub fn user_file_changed_by_code(text: &str, guard: &Guard) -> Option<Change> {
    let mut script = Script { guard, names: HashMap::new() };
    script.read_names(text);
    let mut unknown_delete = loose_deletes().is_match(text);
    let mut check = |place: Place, delete: bool| match place {
        Place::Users(path) => Some(Change { path, removes: delete }),
        Place::Unknown if delete => {
            unknown_delete = true;
            None
        }
        _ => None,
    };
    for m in deletes().find_iter(text) {
        // `ignore_errors=True` isn't a path.
        for (i, arg) in arguments(text, m.end()).iter().take(2).enumerate().filter(|(_, a)| !keyword().is_match(a)) {
            // The second one is where it goes.
            if let Some(change) = check(script.place(arg, 0), i == 0) {
                return Some(change);
            }
        }
    }
    for m in path_deletes().find_iter(text) {
        let args = arguments(text, m.end());
        // `os.rename(...)` was read above.
        let on = receiver(text, m.start());
        if matches!(on.rsplit('.').next().unwrap_or(on), "os" | "shutil" | "fs" | "fsp" | "promises" | "File" | "Dir" | "FileUtils" | "Deno") {
            continue;
        }
        // `df.rename(columns=...)` is a table, not a file.
        let table = args.first().is_some_and(|a| a.starts_with('{') || a.starts_with("columns") || a.starts_with("index") || a.starts_with("str."));
        if !table {
            if let Some(change) = check(script.place(on, 0), true) {
                return Some(change);
            }
        }
    }
    for m in saves().find_iter(text) {
        if let Some(change) = arguments(text, m.end()).first().and_then(|a| check(script.place(a, 0), false)) {
            return Some(change);
        }
    }
    for m in opens().find_iter(text) {
        let args = arguments(text, m.end());
        if args.iter().skip(1).any(|a| write_mode().is_match(a)) {
            if let Some(change) = check(script.place(&args[0], 0), false) {
                return Some(change);
            }
        }
    }
    for m in copies().find_iter(text) {
        if let Some(change) = arguments(text, m.end()).get(1).and_then(|a| check(script.place(a, 0), false)) {
            return Some(change);
        }
    }
    for m in path_saves().find_iter(text) {
        if let Some(change) = check(script.place(receiver(text, m.start()), 0), false) {
            return Some(change);
        }
    }
    for m in shell_calls().find_iter(text) {
        let args = arguments(text, m.end());
        let Some(first) = args.first() else { continue };
        if let Some(open) = string_literal().find(first) {
            let inner = first[open.end()..].trim_end_matches(['"', '\'', '`']);
            if let Some(change) = guard.changed_by(inner) {
                return Some(change);
            }
        }
    }
    guard.mentioned_in(text).filter(|_| unknown_delete).map(|path| Change { path, removes: true })
}
