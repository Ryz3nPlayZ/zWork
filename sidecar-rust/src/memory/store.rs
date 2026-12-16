//! The memory folder: one plain Markdown file per thing zWork remembers, in
//! `ZWORK_HOME/memory/` (subfolders allowed, e.g. `meetings/`). The files are
//! the truth. The person can open, edit, add or delete them in any editor, and
//! a SQLite full-text index (`ZWORK_HOME/memory-index.sqlite`) catches up with
//! the folder before every search, so edits made outside zWork count at once.
//!
//! Each file starts with a small YAML front matter block and may link other
//! memories by title with `[[wikilinks]]`. The format is in docs/MEMORY.md.
//!
//! The note format matches basic-memory (basicmachines-co/basic-memory):
//! front matter `title` / `type` / `tags` / `permalink`, observations as
//! `- [category] text #tag (context)` and relations as `- relation [[Target]]`,
//! so a basic-memory folder and this one can be swapped. basic-memory is
//! AGPL-3.0, so only its published format (NOTE-FORMAT.md) was followed; none
//! of its code is in zWork. The parser and index here are zWork's own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Entry {
    /// Path inside the memory folder without `.md`, `/`-separated (`meetings/weekly-sync`).
    pub id: String,
    pub title: String,
    pub kind: String,
    pub tags: Vec<String>,
    /// Where it came from: `chat`, `you`, `meeting`, `scheduled job`...
    pub source: String,
    /// RFC 3339.
    pub created: String,
    pub updated: String,
    pub body: String,
    /// Titles this entry links to with `[[...]]`.
    pub links: Vec<String>,
    /// Front matter keys zWork doesn't use, kept as written so a save never drops them.
    #[serde(skip)]
    extra: Vec<(String, String)>,
}

fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The memory folder. Made on first use, bringing in entries from the old
/// USER.md / MEMORY.md files once so nothing saved before is lost.
pub fn dir() -> PathBuf {
    let d = crate::paths::home_dir().join("memory");
    if !d.exists() {
        let _ = std::fs::create_dir_all(&d);
        import_old_files();
    }
    d
}

fn index_path() -> PathBuf {
    crate::paths::home_dir().join("memory-index.sqlite")
}

/// A memory id as a path inside the folder, or nothing if it could leave it.
fn path_for(id: &str) -> Option<PathBuf> {
    let ok = !id.is_empty()
        && id.split('/').all(|part| {
            !part.is_empty() && !part.starts_with('.') && part.chars().all(|c| c.is_alphanumeric() || "-_ ".contains(c))
        });
    ok.then(|| dir().join(format!("{id}.md")))
}

fn wikilinks(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        // [[Title|shown text]] links to Title.
        let target = after[..end].split('|').next().unwrap_or("").trim();
        if !target.is_empty() && !target.contains('\n') && !out.iter().any(|l| l.eq_ignore_ascii_case(target)) {
            out.push(target.to_string());
        }
        rest = &after[end + 2..];
    }
    out
}

/// A YAML scalar as text: quotes removed, `"..."` escapes read.
fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        return serde_json::from_str::<String>(v).unwrap_or_else(|_| v[1..v.len() - 1].to_string());
    }
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return v[1..v.len() - 1].replace("''", "'");
    }
    v.to_string()
}

/// A value safe to write after `key: `: plain when YAML would read it back
/// unchanged, else double-quoted (JSON strings are valid YAML).
fn yaml_str(v: &str) -> String {
    let v = one_line(v);
    let plain = !v.is_empty()
        && !v.starts_with(|c: char| "-?:,[]{}#&*!|>'\"%@`".contains(c))
        && !v.contains(": ")
        && !v.contains(" #")
        && !v.ends_with(':')
        && !["true", "false", "yes", "no", "null", "~", "on", "off"].contains(&v.to_lowercase().as_str())
        && v.parse::<f64>().is_err();
    if plain { v } else { serde_json::to_string(&v).unwrap_or_default() }
}

/// `[a, b]`, `a, b`, or the items of a YAML block list (`- a` lines).
fn parse_tags(v: &str) -> Vec<String> {
    let v = v.trim();
    let items: Vec<&str> = if v.lines().count() > 1 || v.starts_with("- ") {
        v.lines().filter_map(|l| l.trim().strip_prefix('-')).collect()
    } else {
        v.trim_start_matches('[').trim_end_matches(']').split(',').collect()
    };
    items.into_iter().map(unquote).map(|t| t.trim_start_matches('#').to_string()).filter(|t| !t.is_empty()).collect()
}

/// One line, so a value can't break out of the front matter.
fn one_line(v: &str) -> String {
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Front matter as (key, raw value) pairs. A value runs on over indented or
/// `- ` lines, so YAML block lists and nested maps stay whole.
fn front_pairs(front: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in front.lines() {
        let continues = line.starts_with([' ', '\t']) || line.starts_with("- ") || line == "-";
        match (continues, out.last_mut()) {
            (true, Some((_, v))) => {
                v.push('\n');
                v.push_str(line);
            }
            _ => {
                if let Some((k, v)) = line.split_once(':') {
                    out.push((k.trim().to_string(), v.to_string()));
                }
            }
        }
    }
    out
}

/// Parse a memory file. Lenient: front matter is optional, unknown keys are
/// kept, a missing title falls back to the first heading or the file name.
/// Reads the basic-memory note format (title, type, tags, permalink; see
/// docs/MEMORY.md), so its notes and zWork's are interchangeable.
pub fn parse(id: &str, text: &str) -> Entry {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let mut e = Entry { id: id.to_string(), ..Default::default() };
    let mut body = text.as_str();
    if let Some(rest) = text.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---").or_else(|| rest.starts_with("---").then_some(0)) {
            let front = &rest[..end];
            body = rest[end..].trim_start_matches('\n').strip_prefix("---").unwrap_or("");
            for (k, v) in front_pairs(front) {
                match k.to_lowercase().as_str() {
                    "title" => e.title = unquote(&v),
                    "type" | "kind" => e.kind = unquote(&v).to_lowercase(),
                    "tags" => e.tags = parse_tags(&v),
                    "source" => e.source = unquote(&v),
                    "created" => e.created = unquote(&v),
                    "updated" => e.updated = unquote(&v),
                    "" => {}
                    _ => e.extra.push((k, v)),
                }
            }
        }
    }
    e.body = body.trim().to_string();
    if e.title.is_empty() {
        e.title = e
            .body
            .lines()
            .find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string()))
            .unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id).replace(['-', '_'], " "));
    }
    if e.kind.is_empty() {
        e.kind = "note".into();
    }
    e.links = wikilinks(&e.body);
    e
}

pub fn render(e: &Entry) -> String {
    let mut s = format!("---\ntitle: {}\ntype: {}\n", yaml_str(&e.title), yaml_str(&e.kind));
    if !e.tags.is_empty() {
        s.push_str(&format!("tags: [{}]\n", e.tags.iter().map(|t| yaml_str(&t.replace(',', " "))).collect::<Vec<_>>().join(", ")));
    }
    if !e.source.is_empty() {
        s.push_str(&format!("source: {}\n", yaml_str(&e.source)));
    }
    for (k, v) in &e.extra {
        s.push_str(&format!("{k}:{v}\n"));
    }
    s.push_str(&format!("created: {}\nupdated: {}\n---\n\n{}\n", e.created, e.updated, e.body.trim()));
    s
}

fn modified(path: &Path) -> String {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn load(id: &str, path: &Path) -> Option<Entry> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut e = parse(id, &text);
    if e.updated.is_empty() {
        e.updated = modified(path);
    }
    if e.created.is_empty() {
        e.created = e.updated.clone();
    }
    Some(e)
}

/// Every `.md` file in the folder (dot folders skipped), as (id, path).
fn files() -> Vec<(String, PathBuf)> {
    fn walk(root: &Path, at: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(at) else { return };
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() && depth < 4 {
                walk(root, &p, depth + 1, out);
            } else if p.extension().is_some_and(|x| x == "md") {
                if let Ok(rel) = p.strip_prefix(root) {
                    let id = rel.with_extension("").to_string_lossy().replace('\\', "/");
                    out.push((id, p));
                }
            }
        }
    }
    let root = dir();
    let mut out = Vec::new();
    walk(&root, &root, 0, &mut out);
    out
}

/// Everything remembered, newest first.
pub fn all() -> Vec<Entry> {
    let mut v: Vec<Entry> = files().iter().filter_map(|(id, p)| load(id, p)).collect();
    v.sort_by(|a, b| b.updated.cmp(&a.updated));
    v
}

pub fn get(id: &str) -> Option<Entry> {
    load(id, &path_for(id)?)
}

fn slug(title: &str) -> String {
    let s: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let s: String = s.chars().take(60).collect::<String>().trim_end_matches('-').to_string();
    if s.is_empty() { "memory".into() } else { s }
}

fn clean_kind(kind: &str) -> String {
    let k = one_line(kind).to_lowercase();
    if k.is_empty() { "fact".into() } else { k }
}

pub fn create(title: &str, body: &str, kind: &str, source: &str) -> Result<Entry, String> {
    let title = one_line(title);
    let body = body.trim();
    if title.is_empty() && body.is_empty() {
        return Err("Nothing to remember: the memory is empty.".into());
    }
    let title = if title.is_empty() { body.chars().take(80).collect::<String>() } else { title.chars().take(200).collect() };
    let _ = dir(); // makes the folder (and imports old files) before the lock: import calls create
    let _guard = write_lock();
    let base = slug(&title);
    let mut id = base.clone();
    let mut n = 2;
    while path_for(&id).is_some_and(|p| p.exists()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let t = now();
    let e = Entry {
        id: id.clone(),
        title,
        kind: clean_kind(kind),
        source: one_line(source),
        created: t.clone(),
        updated: t,
        body: body.to_string(),
        links: wikilinks(body),
        // basic-memory's stable id for a note; kept as written from then on.
        extra: vec![("permalink".into(), format!(" {id}"))],
        ..Default::default()
    };
    let path = path_for(&id).ok_or("That memory name can't be used.")?;
    crate::paths::replace_file(&path, render(&e).as_bytes()).map_err(|e| e.to_string())?;
    Ok(e)
}

/// Change an entry's title, body or kind. `None` leaves a field as it is.
pub fn update(id: &str, title: Option<&str>, body: Option<&str>, kind: Option<&str>) -> Result<Entry, String> {
    let path = path_for(id).ok_or("No such memory.")?;
    let _guard = write_lock();
    let mut e = load(id, &path).ok_or("No such memory.")?;
    if let Some(t) = title.map(one_line).filter(|t| !t.is_empty()) {
        e.title = t.chars().take(200).collect();
    }
    if let Some(b) = body {
        e.body = b.trim().to_string();
        e.links = wikilinks(&e.body);
    }
    if let Some(k) = kind.filter(|k| !k.trim().is_empty()) {
        e.kind = clean_kind(k);
    }
    e.updated = now();
    crate::paths::replace_file(&path, render(&e).as_bytes()).map_err(|e| e.to_string())?;
    Ok(e)
}

/// Replace an entry's tags.
pub fn set_tags(id: &str, tags: &[String]) -> Result<Entry, String> {
    let path = path_for(id).ok_or("No such memory.")?;
    let _guard = write_lock();
    let mut e = load(id, &path).ok_or("No such memory.")?;
    e.tags = tags.iter().map(|t| one_line(t)).filter(|t| !t.is_empty()).collect();
    crate::paths::replace_file(&path, render(&e).as_bytes()).map_err(|e| e.to_string())?;
    Ok(e)
}

pub fn delete(id: &str) -> bool {
    let Some(path) = path_for(id) else { return false };
    let _guard = write_lock();
    std::fs::remove_file(path).is_ok()
}

/// Delete every memory zWork keeps (the whole folder) and its index.
pub fn delete_all() -> std::io::Result<()> {
    let _guard = write_lock();
    let d = crate::paths::home_dir().join("memory");
    let _ = std::fs::remove_file(index_path());
    match std::fs::remove_dir_all(&d) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => std::fs::create_dir_all(&d),
    }
}

/// The one entry whose title or text contains `needle` (any case). Several is
/// an error so a short piece can't change or delete the wrong memory.
pub fn find_one(needle: &str) -> Result<Entry, String> {
    let n = needle.trim().to_lowercase();
    if n.is_empty() {
        return Err("Say which memory you mean: pass a short piece of it as old_text.".into());
    }
    let mut hits: Vec<Entry> = all()
        .into_iter()
        .filter(|e| e.title.to_lowercase().contains(&n) || e.body.to_lowercase().contains(&n))
        .collect();
    match hits.len() {
        1 => Ok(hits.remove(0)),
        0 => Err(format!("No saved memory contains '{}'.", needle.trim())),
        k => Err(format!("{k} memories contain '{}'. Use a longer piece of the one you mean.", needle.trim())),
    }
}

// ─── Index ───────────────────────────────────────────────────────────────────

fn open_index() -> rusqlite::Result<Connection> {
    let conn = Connection::open(index_path())?;
    conn.busy_timeout(std::time::Duration::from_secs(3))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS files(id TEXT PRIMARY KEY, stamp TEXT NOT NULL);
         CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(id UNINDEXED, title, body, tags, tokenize='porter unicode61');
         CREATE TABLE IF NOT EXISTS links(src TEXT NOT NULL, dst TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS links_dst ON links(dst);",
    )?;
    Ok(conn)
}

fn stamp(path: &Path) -> String {
    std::fs::metadata(path)
        .map(|m| {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            format!("{t}:{}", m.len())
        })
        .unwrap_or_default()
}

/// Bring the index up to date with the folder: new and changed files are
/// read again, deleted ones dropped. Only files whose time or size moved are read.
pub fn sync() -> rusqlite::Result<Connection> {
    let mut conn = open_index()?;
    let on_disk: HashMap<String, PathBuf> = files().into_iter().collect();
    let known: HashMap<String, String> = {
        let mut st = conn.prepare("SELECT id, stamp FROM files")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.flatten().collect()
    };
    let tx = conn.transaction()?;
    for id in known.keys().filter(|id| !on_disk.contains_key(*id)) {
        tx.execute("DELETE FROM files WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM fts WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM links WHERE src = ?1", params![id])?;
    }
    for (id, path) in &on_disk {
        let s = stamp(path);
        if known.get(id) == Some(&s) {
            continue;
        }
        let Some(e) = load(id, path) else { continue };
        tx.execute("INSERT OR REPLACE INTO files(id, stamp) VALUES (?1, ?2)", params![id, s])?;
        tx.execute("DELETE FROM fts WHERE id = ?1", params![id])?;
        tx.execute(
            "INSERT INTO fts(id, title, body, tags) VALUES (?1, ?2, ?3, ?4)",
            params![id, e.title, e.body, e.tags.join(" ")],
        )?;
        tx.execute("DELETE FROM links WHERE src = ?1", params![id])?;
        for l in &e.links {
            tx.execute("INSERT INTO links(src, dst) VALUES (?1, ?2)", params![id, l.to_lowercase()])?;
        }
    }
    tx.commit()?;
    Ok(conn)
}

/// Words of a query as an FTS5 expression: each word quoted (so punctuation
/// can't be read as syntax) and matched as a prefix.
fn fts_query(q: &str, joiner: &str) -> String {
    q.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
        .map(|w| format!("\"{w}\"*"))
        .collect::<Vec<_>>()
        .join(joiner)
}

/// Best matches for `query`: entries with every word first, then any word.
pub fn search(query: &str, limit: usize) -> Vec<Entry> {
    let Ok(conn) = sync() else { return Vec::new() };
    let run = |expr: &str| -> Vec<String> {
        if expr.is_empty() {
            return Vec::new();
        }
        let Ok(mut st) = conn.prepare("SELECT id FROM fts WHERE fts MATCH ?1 ORDER BY bm25(fts, 0.0, 5.0, 1.0, 2.0) LIMIT ?2") else {
            return Vec::new();
        };
        st.query_map(params![expr, limit as i64], |r| r.get::<_, String>(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    };
    let mut ids = run(&fts_query(query, " "));
    if ids.is_empty() {
        ids = run(&fts_query(query, " OR "));
    }
    ids.iter().filter_map(|id| get(id)).collect()
}

/// Ids of entries that link to this title with `[[...]]`.
pub fn backlinks(title: &str) -> Vec<String> {
    let Ok(conn) = sync() else { return Vec::new() };
    let Ok(mut st) = conn.prepare("SELECT DISTINCT src FROM links WHERE dst = ?1 ORDER BY src") else { return Vec::new() };
    st.query_map(params![title.to_lowercase()], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// The entry a `[[title]]` points at, if one has that title.
pub fn by_title(title: &str) -> Option<Entry> {
    all().into_iter().find(|e| e.title.eq_ignore_ascii_case(title.trim()))
}

/// The old memory kept facts in `memories/USER.md` and `memories/MEMORY.md`,
/// separated by `§` lines. Each becomes a file here; the old files stay.
fn import_old_files() {
    use crate::paths::{memory_md_path, memory_path, user_md_path};
    // memory.md is the older single file from before memories/MEMORY.md.
    let general = if memory_md_path().exists() { memory_md_path() } else { memory_path() };
    for (path, kind) in [(user_md_path(), "preference"), (general, "fact")] {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        for fact in text.split("\n§\n").map(str::trim).filter(|s| !s.is_empty()) {
            let _ = create(&fact.chars().take(80).collect::<String>(), fact, kind, "earlier memory");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn with_home<T>(f: impl FnOnce() -> T) -> T {
        let _g = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-mem-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);
        let out = f();
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
        out
    }

    #[test]
    fn parse_is_lenient_and_render_round_trips() {
        let e = parse("meetings/sync", "---\ntitle: \"Weekly sync\"\ntype: meeting\ntags: [team, q4]\nattendees: Dana, Lee\ncreated: 2026-12-01T10:00:00Z\nupdated: 2026-12-02T10:00:00Z\n---\n\nTalked about [[Budget 2027]] and [[Hiring|hires]].\n");
        assert_eq!(e.title, "Weekly sync");
        assert_eq!(e.kind, "meeting");
        assert_eq!(e.tags, vec!["team", "q4"]);
        assert_eq!(e.links, vec!["Budget 2027", "Hiring"]);
        let again = parse("meetings/sync", &render(&e));
        assert_eq!(again, e, "unknown keys like attendees survive a save");

        let bare = parse("ideas/new-logo", "# New logo\n\nRound, green.");
        assert_eq!((bare.title.as_str(), bare.kind.as_str()), ("New logo", "note"));
        assert_eq!(parse("x/plain-file", "just text").title, "plain file");
        // A title can't inject front matter lines.
        let sneaky = Entry { title: "a\ntype: evil".into(), kind: "fact".into(), ..Default::default() };
        assert_eq!(parse("s", &render(&sneaky)).kind, "fact");
    }

    #[test]
    fn basic_memory_notes_read_and_write_back() {
        // As basic-memory writes it (yaml.dump: block list for tags).
        let text = "---\ntitle: 'Coffee: brewing methods'\ntype: note\ntags:\n- coffee\n- brewing\npermalink: coffee-brewing-methods\nschema:\n  name: string\n---\n\n# Coffee\n\n## Observations\n- [method] Pour over is clearer #brewing\n\n## Relations\n- relates_to [[Coffee Bean Origins]]\n";
        let e = parse("coffee-brewing-methods", text);
        assert_eq!(e.title, "Coffee: brewing methods");
        assert_eq!(e.tags, vec!["coffee", "brewing"]);
        assert_eq!(e.links, vec!["Coffee Bean Origins"]);
        let out = render(&e);
        assert!(out.contains("title: \"Coffee: brewing methods\"\n"), "{out}");
        assert!(out.contains("permalink: coffee-brewing-methods\n") && out.contains("schema:\n  name: string\n"), "{out}");
        assert_eq!(parse(&e.id, &out), e);
        for v in ["yes", "12", "- x", "a #b", "plain words"] {
            assert_eq!(unquote(&yaml_str(v)), v);
        }
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        with_home(|| {
            for bad in ["../x", "/etc/passwd", "a/../../b", ".hidden", "a\\b", ""] {
                assert!(path_for(bad).is_none(), "{bad}");
            }
            assert!(path_for("meetings/weekly-sync").is_some());
        })
    }

    #[test]
    fn create_update_delete_and_search_follow_the_files() {
        with_home(|| {
            let a = create("Invoices go out on the 1st", "Send from the billing address. See [[Billing]].", "fact", "chat").unwrap();
            let b = create("Prefers short replies", "Keep answers to a few lines.", "preference", "you").unwrap();
            let dup = create("Invoices go out on the 1st", "dup title", "fact", "chat").unwrap();
            assert_eq!(dup.id, format!("{}-2", a.id));
            assert!(delete(&dup.id));
            assert_eq!(search("invoice", 5).first().map(|e| e.id.clone()), Some(a.id.clone()), "prefix and stemming match");
            assert_eq!(backlinks("billing"), vec![a.id.clone()]);

            // Edited in another app: the index picks it up on the next search.
            let path = path_for(&b.id).unwrap();
            std::fs::write(&path, "---\ntitle: Prefers bullet points\ntype: preference\n---\n\nUse bullets.").unwrap();
            assert_eq!(search("bullets", 5).len(), 1);
            assert!(search("short replies", 5).iter().all(|e| e.id != b.id));

            // A file dropped in by hand (or by meeting notes) is found too.
            std::fs::create_dir_all(dir().join("meetings")).unwrap();
            std::fs::write(dir().join("meetings/kickoff.md"), "# Kickoff with Acme\n\nBudget is 40k.").unwrap();
            assert_eq!(search("acme budget", 5).first().map(|e| e.id.as_str()), Some("meetings/kickoff"));

            let u = update(&a.id, None, Some("Now on the 5th."), None).unwrap();
            assert_eq!(u.title, "Invoices go out on the 1st");
            assert!(backlinks("billing").is_empty(), "removed link drops out of the index");
            assert!(find_one("5th").is_ok());

            assert!(delete(&a.id));
            std::fs::remove_file(dir().join("meetings/kickoff.md")).unwrap();
            assert!(search("acme", 5).is_empty(), "deleted file leaves the index");
            assert!(search("\"; DROP TABLE fts; --", 5).is_empty(), "query syntax is quoted");
        })
    }

    #[test]
    fn old_user_and_memory_files_are_brought_in_once() {
        with_home(|| {
            let old = crate::paths::memories_dir();
            std::fs::write(old.join("USER.md"), "Name is Sam\n§\nLikes tables").unwrap();
            std::fs::write(old.join("MEMORY.md"), "Report due Friday").unwrap();
            let all = all();
            assert_eq!(all.len(), 3);
            assert_eq!(all.iter().filter(|e| e.kind == "preference").count(), 2);
            assert!(old.join("USER.md").exists(), "old files stay");
            assert_eq!(super::all().len(), 3, "not imported twice");
        })
    }
}
