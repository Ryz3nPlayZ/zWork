//! Refuse searches that sweep the whole home folder or the whole disk. On a
//! Mac each pass walks Photos, Music, Documents, Downloads and other apps'
//! data, and the system asks the user for access to each, again and again.

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const WHY: &str = "Not run: this searches the whole home folder or the whole disk, which makes the computer ask the user for access to their Photos, Music, Documents and Downloads. Search only the folder the user pointed to, or zWork's workspace.";

/// A search command (find, rg, du, grep -r, ls -R) given a bare root as a path:
/// `~`, `$HOME`, `/Users/<name>`, `/home/<name>` or `/`.
// shortcut: `cd ~ && find .` slips through; add cwd tracking if models start doing that.
fn root_search() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?:^|[\s;&|(])(?:find|rg|du|grep\s[^;&|]*-[a-zA-Z]*[rR][a-zA-Z]*|ls\s[^;&|]*-[a-zA-Z]*R[a-zA-Z]*)\s(?:[^;&|]*\s)?["']?(?:(?:~|\$HOME|\$\{HOME\}|/(?:Users|home)/[^/\s"';|&)]+)/?|/)["']?(?:\s|$|[;&|)])"#,
        )
        .expect("valid regex")
    })
}

fn is_root(path: &str) -> bool {
    let p = path.trim();
    if p.is_empty() {
        return false; // no path = the tool's working folder
    }
    let p = p.trim_end_matches('/');
    if p.is_empty() || p == "~" || p == "$HOME" || p == "${HOME}" {
        return true;
    }
    let parts: Vec<&str> = p.trim_start_matches('/').split('/').collect();
    (p.starts_with("/Users/") || p.starts_with("/home/")) && parts.len() == 2
}

/// Why a tool call must not run, if it would sweep the home folder or disk.
pub fn refuse(tool: &str, params: &Value) -> Option<&'static str> {
    let field = |k: &str| params.get(k).and_then(Value::as_str);
    let hit = match tool {
        "bash" => field("command").is_some_and(|c| root_search().is_match(c)),
        "find" | "grep" => field("path").is_some_and(is_root),
        _ => false,
    };
    hit.then_some(WHY)
}

#[cfg(test)]
mod tests {
    use super::refuse;
    use serde_json::json;

    fn bash(c: &str) -> bool {
        refuse("bash", &json!({ "command": c })).is_some()
    }

    #[test]
    fn whole_home_or_disk_searches_are_refused() {
        assert!(bash("find /Users/zemuliu -type f -name '*checked.pdf' -print 2>/dev/null | head"));
        assert!(bash("find ~ -name x"));
        assert!(bash("find \"$HOME\" -name x"));
        assert!(bash("find / -name x 2>/dev/null"));
        assert!(bash("ls -la && grep -rn foo ~"));
        assert!(bash("rg -l Walden /Users/zemuliu/"));
        assert!(bash("du -sh ~/"));
        assert!(refuse("find", &json!({ "path": "/Users/zemuliu", "pattern": "**/*" })).is_some());
        assert!(refuse("grep", &json!({ "path": "~", "pattern": "x" })).is_some());
    }

    #[test]
    fn named_folders_still_run() {
        assert!(!bash("find /Users/zemuliu/Downloads -maxdepth 2 -type f"));
        assert!(!bash("find /Users/zemuliu/Downloads /Users/zemuliu/Desktop -name '*x*'"));
        assert!(!bash("grep -rn foo ~/Documents/notes"));
        assert!(!bash("ls -la ~"));
        assert!(!bash("python3 script.py --out /tmp/x"));
        assert!(!bash("find . -name '*.pdf'"));
        assert!(!bash("find . -name x | head; ls -R ./out 2>/dev/null"));
        assert!(refuse("find", &json!({ "path": "/Users/zemuliu/Downloads", "pattern": "*" })).is_none());
        assert!(refuse("find", &json!({ "pattern": "*" })).is_none());
        assert!(refuse("ls", &json!({ "path": "/Users/zemuliu" })).is_none());
    }
}
