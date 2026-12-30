//! `symbols`: a fast, dependency-free code outline. Scans source files
//! (respecting `.gitignore`, skipping build folders) and lists function,
//! class, type, constant and other definitions as `path:line: kind name`.
//! For reading a codebase before deciding what to `read` in full.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ToolFuture};
use crate::harness::types::AbortSignal;

use super::path_utils::{relative_posix, resolve_to_cwd};
use super::truncate::{format_size, truncate_head, TruncationOptions, DEFAULT_MAX_BYTES};
use super::walk::{glob_to_regex, walk, WalkEntry, WalkOptions};

pub const SYMBOLS_SNIPPET: &str = "Find function, class, type and constant definitions across the codebase";
pub const DEFAULT_SYMBOL_LIMIT: usize = 200;
const MAX_SYMBOL_LIMIT: usize = 2000;
const MAX_FILE_BYTES: u64 = 1_500_000;

/// Folders that are generated or vendor code in most projects. Skipped even
/// when the repository has no `.gitignore` covering them.
const SKIP_DIRS: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", ".next", ".nuxt", ".output", ".svelte-kit",
    "vendor", "__pycache__", ".venv", "venv", "env", ".tox", ".mypy_cache", ".pytest_cache",
    "coverage", ".turbo", ".parcel-cache", ".gradle", ".idea", ".cache", "Pods",
];

static RUST_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+(?:"[^"]*"\s+)?)?(fn|struct|enum|trait|mod|type|const|static|union)\s+([^\s<({;:,]+)"#).unwrap()
});
static RUST_MACRO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*macro_rules!\s+([A-Za-z_]\w*)").unwrap());
static RUST_IMPL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:unsafe\s+)?impl\b\s*(.*)$").unwrap());
static TS_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?(?:async\s+)?(?:const\s+)?(function\s*\*?|class|interface|type|enum|namespace|module)\s+([A-Za-z_$][\w$]*)").unwrap()
});
static TS_VAR_FN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=;\n]+)?=\s*(?:async\s+)?(?:function\b|\([^)]*\)\s*(?::[^=;\n]+)?=>|[A-Za-z_$][\w$]*\s*=>)").unwrap()
});
static TS_METHOD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s{2,}(?:(?:public|private|protected|static|async|override|readonly|abstract|get|set)\s+)*(#?[A-Za-z_$][\w$]*)\s*(?:<[^>]*>)?\s*\([^)]*\)\s*(?::\s*[^{;=]+)?\{\s*$").unwrap()
});
static PY_DEF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:async\s+)?def\s+([A-Za-z_]\w*)").unwrap());
static PY_CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*class\s+([A-Za-z_]\w*)").unwrap());
static GO_FUNC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*func\s+(?:(\([^)]*\))\s*)?([A-Za-z_]\w*)").unwrap());
static GO_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*type\s+([A-Za-z_]\w*)\s*(struct|interface)?\b").unwrap());
static TYPE_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?:public|private|protected|internal|static|final|abstract|sealed|partial|open|data|inline|export|extern|virtual|override|readonly)\s+)*(class|interface|enum|struct|record|trait|object|protocol|union|actor|namespace)\s+([A-Za-z_][\w.]*)").unwrap()
});
static FUNC_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?:public|private|protected|internal|static|final|abstract|sealed|override|suspend|inline|operator|open|tailrec|mutating|nonmutating|fileprivate|open)\s+)*(fun|func|fn)\s+(?:<[^>]*>\s*)?(?:[A-Za-z_][\w.<>?]*\.)?([A-Za-z_]\w*)").unwrap()
});
static RUBY_DECL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(def|class|module)\s+(?:self\.)?([A-Za-z_]\w*[!?=]?)").unwrap());
static PHP_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?:public|private|protected|static|abstract|final)\s+)*(function|class|interface|trait|enum)\s+&?([A-Za-z_]\w*)").unwrap()
});
static C_DEFINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#\s*define\s+([A-Za-z_]\w*)").unwrap());
static SHELL_FUNC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:function\s+)?([A-Za-z_][\w-]*)\s*\(\)\s*\{?").unwrap());

const TS_CONTROL: &[&str] = &["if", "for", "while", "switch", "catch", "return", "else", "do", "try", "with", "function"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    Ts,
    Python,
    Go,
    JavaLike,
    CLike,
    Ruby,
    Php,
    Shell,
}

fn lang_for(path: &Path) -> Option<Lang> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if name.ends_with(".min.js") || name.ends_with(".min.mjs") || name.ends_with(".d.ts") || name.ends_with(".map") || name.ends_with(".lock") {
        return None;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => Lang::Rust,
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Lang::Ts,
        "py" | "pyi" => Lang::Python,
        "go" => Lang::Go,
        "php" => Lang::Php,
        "java" | "cs" | "kt" | "kts" | "swift" | "scala" | "dart" | "groovy" | "vue" | "svelte" => Lang::JavaLike,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "m" | "mm" | "zig" | "proto" => Lang::CLike,
        "rb" => Lang::Ruby,
        "sh" | "bash" | "zsh" => Lang::Shell,
        _ => return None,
    })
}

fn normalize_kind(raw: &str) -> &'static str {
    match raw.trim() {
        "fn" | "func" | "fun" | "def" | "function" | "function*" => "function",
        "class" | "object" | "record" | "actor" => "class",
        "struct" | "union" => "struct",
        "enum" => "enum",
        "interface" | "trait" | "protocol" => "interface",
        "type" => "type",
        "impl" => "impl",
        "mod" | "module" | "namespace" => "module",
        "const" | "static" => "constant",
        "macro_rules!" => "macro",
        _ => "symbol",
    }
}

fn special_name(s: &str) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = collapsed.split(['{', ';']).next().unwrap_or(&collapsed).trim();
    let cut = cut.strip_suffix(" where").unwrap_or(cut);
    let cut = cut.split(" where ").next().unwrap_or(cut).trim();
    cut.chars().take(120).collect()
}

/// Extract `(kind, name)` from one source line.
fn line_symbol(lang: Lang, line: &str) -> Option<(&'static str, String)> {
    if line.len() > 400 {
        return None;
    }
    match lang {
        Lang::Rust => {
            if let Some(c) = RUST_MACRO.captures(line) {
                return Some(("macro", c[1].to_string()));
            }
            if let Some(c) = RUST_IMPL.captures(line) {
                let raw = special_name(&c[1]);
                if raw.is_empty() {
                    return Some(("impl", "impl".to_string()));
                }
                if raw.starts_with('<') {
                    return Some(("impl", format!("impl{raw}")));
                }
                return Some(("impl", format!("impl {raw}")));
            }
            let c = RUST_DECL.captures(line)?;
            let kind = normalize_kind(&c[1]);
            let name = c[2].trim_end_matches('!').to_string();
            Some((kind, name))
        }
        Lang::Ts => {
            if let Some(c) = TS_DECL.captures(line) {
                let raw = c[1].trim_start_matches("function").trim();
                let kind = if c[1].starts_with("function") {
                    "function"
                } else if raw == "namespace" || raw == "module" {
                    "module"
                } else {
                    normalize_kind(raw)
                };
                return Some((kind, c[2].to_string()));
            }
            if let Some(c) = TS_VAR_FN.captures(line) {
                return Some(("function", c[1].to_string()));
            }
            if let Some(c) = TS_METHOD.captures(line) {
                let name = c[1].trim_start_matches('#').to_string();
                let base = c[1].trim_start_matches('#');
                if !TS_CONTROL.contains(&base) && !base.is_empty() {
                    return Some(("method", name));
                }
            }
            None
        }
        Lang::Python => {
            if let Some(c) = PY_DEF.captures(line) {
                return Some(("function", c[1].to_string()));
            }
            PY_CLASS.captures(line).map(|c| ("class", c[1].to_string()))
        }
        Lang::Go => {
            if let Some(c) = GO_FUNC.captures(line) {
                let kind = if c.get(1).is_some() { "method" } else { "function" };
                return Some((kind, c[2].to_string()));
            }
            let c = GO_TYPE.captures(line)?;
            let kind = match c.get(2).map(|m| m.as_str()) {
                Some("struct") => "struct",
                Some("interface") => "interface",
                _ => "type",
            };
            Some((kind, c[1].to_string()))
        }
        Lang::JavaLike => {
            if let Some(c) = TYPE_DECL.captures(line) {
                let raw = c[1].as_ref();
                let kind = if raw == "namespace" { "module" } else { normalize_kind(raw) };
                return Some((kind, c[2].to_string()));
            }
            FUNC_DECL.captures(line).map(|c| ("function", c[2].to_string()))
        }
        Lang::CLike => {
            if let Some(c) = C_DEFINE.captures(line) {
                return Some(("macro", c[1].to_string()));
            }
            if let Some(c) = TYPE_DECL.captures(line) {
                let kind = normalize_kind(&c[1]);
                return Some((kind, c[2].to_string()));
            }
            FUNC_DECL.captures(line).map(|c| ("function", c[2].to_string()))
        }
        Lang::Ruby => {
            let c = RUBY_DECL.captures(line)?;
            let kind = match &c[1] {
                "def" => "function",
                "class" => "class",
                _ => "module",
            };
            Some((kind, c[2].to_string()))
        }
        Lang::Php => {
            let c = PHP_DECL.captures(line)?;
            let kind = if &c[1] == "function" { "function" } else { normalize_kind(&c[1]) };
            Some((kind, c[2].to_string()))
        }
        Lang::Shell => {
            let c = SHELL_FUNC.captures(line)?;
            Some(("function", c[1].to_string()))
        }
    }
}

#[derive(serde::Deserialize)]
struct SymbolsArgs {
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    glob: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    limit: Option<f64>,
}

pub struct SymbolsTool {
    cwd: PathBuf,
}

impl SymbolsTool {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into() }
    }
}

struct Found {
    file: String,
    line: usize,
    kind: &'static str,
    name: String,
}

struct Scan<'a> {
    query: Option<String>,
    kinds: Vec<String>,
    glob: Option<Regex>,
    limit: usize,
    signal: Option<&'a AbortSignal>,
    root: PathBuf,
    is_dir: bool,
    found: Vec<Found>,
    limit_reached: bool,
    files_scanned: usize,
}

impl Scan<'_> {
    fn scan_file(&mut self, path: &Path) -> bool {
        if self.found.len() >= self.limit {
            self.limit_reached = true;
            return false;
        }
        let Some(lang) = lang_for(path) else { return true };
        if let Some(g) = &self.glob {
            let rel = relative_posix(path, &self.root).unwrap_or_else(|| path.display().to_string());
            let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !g.is_match(&rel) && !g.is_match(&base) {
                return true;
            }
        }
        let Ok(meta) = std::fs::metadata(path) else { return true };
        if meta.len() > MAX_FILE_BYTES {
            return true;
        }
        let Ok(bytes) = std::fs::read(path) else { return true };
        // Skip binaries.
        if bytes.iter().take(4096).any(|b| *b == 0) {
            return true;
        }
        let text = String::from_utf8_lossy(&bytes);
        let rel = if self.is_dir {
            relative_posix(path, &self.root).unwrap_or_else(|| path.display().to_string())
        } else {
            self.root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        };
        self.files_scanned += 1;
        for (idx, line) in text.lines().enumerate() {
            if self.found.len() >= self.limit {
                self.limit_reached = true;
                return false;
            }
            let Some((kind, name)) = line_symbol(lang, line) else { continue };
            if name.is_empty() {
                continue;
            }
            if !self.kinds.is_empty() && !self.kinds.iter().any(|k| k == kind) {
                continue;
            }
            if let Some(q) = &self.query {
                if !name.to_ascii_lowercase().contains(q) {
                    continue;
                }
            }
            self.found.push(Found { file: rel.clone(), line: idx + 1, kind, name });
        }
        true
    }
}

impl AgentTool for SymbolsTool {
    fn name(&self) -> &str {
        "symbols"
    }
    fn description(&self) -> &str {
        "List function, method, class, struct, interface, type, constant, macro and impl definitions across source files (Rust, TypeScript/JavaScript, Python, Go, Java/Kotlin/C#/Swift, C/C++, Ruby, PHP, shell). Fast outline for navigating a codebase before reading files. Respects .gitignore and skips build folders (node_modules, target, dist, ...). Returns `path:line: kind name` lines."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Only show symbols whose name contains this text (case-insensitive). Omit to list everything." },
                "path": { "type": "string", "description": "File or folder to scan (default: current directory)" },
                "glob": { "type": "string", "description": "Only scan files matching this glob, e.g. '*.rs' or 'src/**/*.ts'" },
                "kind": { "type": "string", "description": "Only show one kind of symbol: function, method, class, struct, enum, interface, type, impl, module, constant, macro" },
                "limit": { "type": "number", "description": format!("Maximum number of symbols to return (default: {DEFAULT_SYMBOL_LIMIT})") }
            }
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some(SYMBOLS_SNIPPET)
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            if signal.map(|s| s.is_aborted()).unwrap_or(false) {
                return Err("Operation aborted".into());
            }
            let args: SymbolsArgs = serde_json::from_value(params).map_err(|e| format!("Invalid symbols arguments: {e}"))?;
            let target = resolve_to_cwd(args.path.as_deref().unwrap_or("."), &self.cwd);
            let meta = std::fs::metadata(&target).map_err(|_| format!("Path not found: {}", target.display()))?;
            let is_dir = meta.is_dir();
            let query = args.query.as_deref().map(|q| q.trim().to_ascii_lowercase()).filter(|q| !q.is_empty());
            let kinds: Vec<String> = args
                .kind
                .as_deref()
                .map(|k| k.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let glob = match args.glob.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                Some(g) => Some(glob_to_regex(g, false)?),
                None => None,
            };
            let limit = args.limit.map(|l| (l as usize).clamp(1, MAX_SYMBOL_LIMIT)).unwrap_or(DEFAULT_SYMBOL_LIMIT);
            let signal_owned = signal.cloned();
            let target_owned = target.clone();
            let root_for_rel = if is_dir { target.clone() } else { target.parent().map(Path::to_path_buf).unwrap_or_else(|| target.clone()) };
            let found = tokio::task::spawn_blocking(move || -> Result<(Vec<Found>, bool, usize), String> {
                let mut scan = Scan {
                    query,
                    kinds,
                    glob,
                    limit,
                    signal: signal_owned.as_ref(),
                    root: root_for_rel,
                    is_dir,
                    found: Vec::new(),
                    limit_reached: false,
                    files_scanned: 0,
                };
                if is_dir {
                    let skip_dir = |path: &Path| {
                        path.file_name()
                            .map(|n| SKIP_DIRS.contains(&n.to_string_lossy().as_ref()))
                            .unwrap_or(false)
                    };
                    walk(
                        WalkOptions { root: &target_owned, respect_gitignore: true, signal: signal_owned.as_ref(), skip_dir: Some(&skip_dir) },
                        &mut |entry: &WalkEntry| {
                            if entry.is_dir {
                                return true;
                            }
                            scan.scan_file(&entry.path)
                        },
                    )?;
                } else {
                    scan.scan_file(&target_owned);
                }
                if signal_owned.as_ref().map(|s| s.is_aborted()).unwrap_or(false) {
                    return Err("Operation aborted".into());
                }
                Ok((scan.found, scan.limit_reached, scan.files_scanned))
            })
            .await
            .map_err(|e| format!("symbols task failed: {e}"))??;

            let (found, limit_reached, files_scanned) = found;
            if found.is_empty() {
                return Ok(AgentToolResult::text("No matching symbols found.").with_details(json!({ "count": 0, "files_scanned": files_scanned })));
            }
            let raw = found
                .iter()
                .map(|f| format!("{}:{}: {} {}", f.file, f.line, f.kind, f.name))
                .collect::<Vec<_>>()
                .join("\n");
            let truncation = truncate_head(&raw, TruncationOptions::default());
            let mut out = truncation.content.clone();
            let mut notices: Vec<String> = Vec::new();
            if limit_reached {
                notices.push(format!(
                    "Showing the first {limit} symbols (limit reached). Pass a narrower path, kind or query, or raise limit up to {MAX_SYMBOL_LIMIT}."
                ));
            }
            if truncation.truncated {
                notices.push(format!("{} limit reached; narrow the search to see more.", format_size(DEFAULT_MAX_BYTES)));
            }
            if !notices.is_empty() {
                out.push_str(&format!("\n\n[{}]", notices.join(". ")));
            }
            Ok(AgentToolResult::text(out).with_details(json!({
                "count": found.len(),
                "files_scanned": files_scanned,
                "truncated": truncation.truncated || limit_reached,
            })))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn parses_definitions_per_language() {
        let cases: &[(Lang, &str, Option<(&str, &str)>)] = &[
            (Lang::Rust, "pub async fn run_turn(x: u32) {", Some(("function", "run_turn"))),
            (Lang::Rust, "    pub(crate) const MAX: usize = 3;", Some(("constant", "MAX"))),
            (Lang::Rust, "pub struct AgentTool {", Some(("struct", "AgentTool"))),
            (Lang::Rust, "impl<T> Display for Foo<T> {", Some(("impl", "impl<T> Display for Foo<T>"))),
            (Lang::Rust, "macro_rules! my_macro {", Some(("macro", "my_macro"))),
            (Lang::Rust, "    println!(\"hi\");", None),
            (Lang::Ts, "export async function loadChat(id: string) {", Some(("function", "loadChat"))),
            (Lang::Ts, "export const buildThing = async (x: number) => {", Some(("function", "buildThing"))),
            (Lang::Ts, "export interface ChatState {", Some(("interface", "ChatState"))),
            (Lang::Ts, "  async handleClick(e: Event) {", Some(("method", "handleClick"))),
            (Lang::Ts, "  if (ready) {", None),
            (Lang::Python, "    async def fetch(self, url):", Some(("function", "fetch"))),
            (Lang::Python, "class Router(Base):", Some(("class", "Router"))),
            (Lang::Go, "func (s *Server) Handle(w http.ResponseWriter) {", Some(("method", "Handle"))),
            (Lang::Go, "type Config struct {", Some(("struct", "Config"))),
            (Lang::JavaLike, "public static class Builder {", Some(("class", "Builder"))),
            (Lang::JavaLike, "    override fun onCreate(savedInstanceState: Bundle?) {", Some(("function", "onCreate"))),
            (Lang::CLike, "#define MAX_PATH 260", Some(("macro", "MAX_PATH"))),
            (Lang::Ruby, "  def each_item", Some(("function", "each_item"))),
            (Lang::Php, "  public function index() {", Some(("function", "index"))),
            (Lang::Shell, "deploy() {", Some(("function", "deploy"))),
        ];
        for (lang, line, want) in cases {
            let got = line_symbol(*lang, line);
            match want {
                Some((k, n)) => assert_eq!(got.as_ref().map(|(a, b)| (*a, b.as_str())), Some((*k, *n)), "line: {line}"),
                None => assert!(got.is_none(), "line: {line} gave {got:?}"),
            }
        }
    }

    #[tokio::test]
    async fn finds_symbols_with_filters_and_skips_build_dirs() {
        let dir = std::env::temp_dir().join(format!("zwork-symbols-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "pub fn alpha_one() {}\nstruct Beta;\nimpl Beta {\n    pub fn gamma(&self) {}\n}\n").unwrap();
        std::fs::write(dir.join("src/app.ts"), "export class Store {}\nexport function alphaTwo() {}\n").unwrap();
        std::fs::write(dir.join("node_modules/pkg/index.js"), "export function alphaVendor() {}\n").unwrap();
        std::fs::write(dir.join("target/debug/gen.rs"), "pub fn alphaGen() {}\n").unwrap();
        std::fs::write(dir.join("README.md"), "alpha\n").unwrap();
        std::fs::write(dir.join(".gitignore"), "").unwrap();

        let tool = SymbolsTool::new(&dir);
        let r = tool.execute("1", json!({}), None, Arc::new(|_| {})).await.unwrap();
        let text = r.text_content();
        assert!(text.contains("src/lib.rs:1: function alpha_one"), "{text} details={}", r.details);
        assert!(text.contains("src/lib.rs:2: struct Beta"), "{text}");
        assert!(text.contains("src/lib.rs:4: function gamma"), "{text}");
        assert!(text.contains("src/app.ts:1: class Store"), "{text}");
        assert!(!text.contains("alphaVendor"), "{text}");
        assert!(!text.contains("alphaGen"), "{text}");

        let r = tool.execute("2", json!({ "query": "ALPHA" }), None, Arc::new(|_| {})).await.unwrap();
        let text = r.text_content();
        assert!(text.contains("alpha_one") && text.contains("alphaTwo") && !text.contains("Store"), "{text}");

        let r = tool.execute("3", json!({ "kind": "class" }), None, Arc::new(|_| {})).await.unwrap();
        assert_eq!(r.text_content(), "src/app.ts:1: class Store");

        let r = tool.execute("4", json!({ "glob": "*.ts" }), None, Arc::new(|_| {})).await.unwrap();
        assert!(r.text_content().contains("src/app.ts"), "{}", r.text_content());
        assert!(!r.text_content().contains("lib.rs"), "{}", r.text_content());

        let r = tool.execute("5", json!({ "limit": 1 }), None, Arc::new(|_| {})).await.unwrap();
        assert!(r.text_content().contains("limit reached"), "{}", r.text_content());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
