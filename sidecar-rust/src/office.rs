//! `desktop_office` tool — semantic Word (.docx) and Excel (.xlsx) editing
//! without a GUI. Shells out to Python (`python-docx` / `openpyxl`) since there
//! is no pure-Rust equivalent and the export handlers already rely on the same
//! libs. Mirrors the Python `dctl_office` action set.

use serde_json::{json, Value};
use std::time::Duration;

/// Run an inline Python script and return (stdout, stderr, ok).
async fn run_python(script: &str) -> (String, String, bool) {
    crate::runtime::wait_for_setup().await;
    let out = tokio::time::timeout(
        Duration::from_secs(30),
        crate::runtime::python().arg("-c").arg(script).output(),
    )
    .await;
    match out {
        Ok(Ok(o)) => (
            String::from_utf8_lossy(&o.stdout).to_string(),
            String::from_utf8_lossy(&o.stderr).to_string(),
            o.status.success(),
        ),
        Ok(Err(e)) => (String::new(), e.to_string(), false),
        Err(_) => (String::new(), "Timed out (30s)".to_string(), false),
    }
}

/// Escape a string for safe embedding in a Python single-quoted literal.
fn pylit(s: &str) -> String {
    let body = s.replace('\\', "\\\\").replace('\'', "\\'").replace('\n', "\\n").replace('\r', "\\r");
    format!("'{body}'")
}

/// Find and replace across a Word file's body, tables, headers and footers,
/// editing inside runs so bold, italics and fonts stay put. A match split
/// across runs takes the first run's formatting. Expects P, F and R defined.
const WORD_REPLACE: &str = r#"
from docx import Document
from docx.oxml.ns import qn
from docx.text.paragraph import Paragraph

def replace_in(para):
    count, start = 0, 0
    while True:
        runs = para.runs
        i = ''.join(r.text for r in runs).find(F, start)
        if i < 0:
            return count
        j, pos, first = i + len(F), 0, True
        for r in runs:
            a, b = pos, pos + len(r.text)
            pos = b
            # Runs with no text hold field markers, images or footnote
            # references: setting their text would delete those.
            if b <= i or a >= j or a == b:
                continue
            r.text = r.text[:max(i, a) - a] + (R if first else '') + r.text[min(j, b) - a:]
            first = False
        count, start = count + 1, i + len(R)

d = Document(P)
parts = [d.element.body]
for s in d.sections:
    for hf in (s.header, s.footer, s.first_page_header, s.first_page_footer, s.even_page_header, s.even_page_footer):
        if not hf.is_linked_to_previous and all(hf._element is not x for x in parts):
            parts.append(hf._element)
count = sum(replace_in(Paragraph(p, None)) for part in parts for p in part.iter(qn('w:p')))
if count:
    d.save(P)
print(f'Replaced {count} occurrence(s)' if count else 'No matches; the file is unchanged')
"#;

/// Dispatch an office action. Returns a human-readable result string.
pub async fn execute(params: &Value) -> Result<String, String> {
    let kind = params.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let action = params.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let path = params.get("path").and_then(|v| v.as_str()).unwrap_or("");
    if path.is_empty() {
        return Err("Missing 'path' parameter".to_string());
    }

    match kind {
        "word" => word_action(action, params, path).await,
        "excel" => excel_action(action, params, path).await,
        "libreoffice" => {
            // LibreOffice: treat word/xlsx files the same way (python-docx /
            // openpyxl read the OOXML regardless of which suite authored them).
            if path.ends_with(".xlsx") {
                excel_action(action, params, path).await
            } else {
                word_action(action, params, path).await
            }
        }
        _ => Err(format!("Unknown office type '{}': use 'word', 'excel', or 'libreoffice'", kind)),
    }
}

async fn word_action(action: &str, params: &Value, path: &str) -> Result<String, String> {
    let p = pylit(path);
    match action {
        "read" | "inspect" | "paragraphs" => {
            let script = format!(
                "from docx import Document\n\
                 d = Document({p})\n\
                 for i, para in enumerate(d.paragraphs):\n\
                 \x20   print(f'[{{i}}] {{para.style.name}}: {{para.text}}')\n",
                p = p
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out) } else { Err(err) }
        }
        "append" => {
            let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let script = format!(
                "from docx import Document\n\
                 d = Document({p})\n\
                 d.add_paragraph({t})\n\
                 d.save({p})\n\
                 print('Appended paragraph')\n",
                p = p, t = pylit(text)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        "set-paragraph" => {
            let idx = params.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let script = format!(
                "from docx import Document\n\
                 d = Document({p})\n\
                 if {idx} < len(d.paragraphs):\n\
                 \x20   d.paragraphs[{idx}].text = {t}\n\
                 \x20   d.save({p})\n\
                 \x20   print('Updated paragraph {idx}')\n\
                 else:\n\
                 \x20   print('ERROR: index out of range')\n",
                p = p, idx = idx, t = pylit(text)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok {
                if out.contains("ERROR") { Err(out.trim().to_string()) } else { Ok(out.trim().to_string()) }
            } else {
                Err(err)
            }
        }
        "replace" => {
            let find = params.get("find").and_then(|v| v.as_str()).unwrap_or("");
            let repl = params.get("replace").and_then(|v| v.as_str()).unwrap_or("");
            if find.is_empty() {
                return Err("Missing 'find' text to replace".to_string());
            }
            let script = format!("P = {p}\nF = {}\nR = {}\n{WORD_REPLACE}", pylit(find), pylit(repl));
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        _ => Err(format!("Unknown word action '{}'", action)),
    }
}

async fn excel_action(action: &str, params: &Value, path: &str) -> Result<String, String> {
    let p = pylit(path);
    match action {
        "sheets" | "inspect" | "read" => {
            let script = format!(
                "from openpyxl import load_workbook\n\
                 wb = load_workbook({p}, data_only=True)\n\
                 for ws in wb.worksheets:\n\
                 \x20   print(f'Sheet: {{ws.title}} ({{ws.max_row}}x{{ws.max_column}})')\n",
                p = p
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out) } else { Err(err) }
        }
        "write-cell" => {
            let sheet = params.get("sheet").and_then(|v| v.as_str()).unwrap_or("");
            let cell = params.get("cell").and_then(|v| v.as_str()).unwrap_or("");
            let value = params.get("value").and_then(|v| v.as_str()).unwrap_or("");
            let script = format!(
                "from openpyxl import load_workbook\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 ws[{c}] = {v}\n\
                 wb.save({p})\n\
                 print('Wrote cell {c}')\n",
                p = p, s = pylit(sheet), c = pylit(cell), v = pylit(value)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        "write-range" | "fill-table" => {
            // `value` holds a JSON array-of-arrays; write it starting at `cell`.
            let sheet = params.get("sheet").and_then(|v| v.as_str()).unwrap_or("");
            let cell = params.get("cell").and_then(|v| v.as_str()).unwrap_or("A1");
            let value = params.get("value").cloned().unwrap_or(json!([]));
            let script = format!(
                "import json\n\
                 from openpyxl import load_workbook\n\
                 from openpyxl.utils import range_boundaries\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 data = json.loads({v})\n\
                 min_col, min_row, _, _ = range_boundaries({c} + ':' + {c})\n\
                 for ri, row in enumerate(data):\n\
                 \x20   for ci, val in enumerate(row):\n\
                 \x20       ws.cell(row=min_row+ri, column=min_col+ci, value=val)\n\
                 wb.save({p})\n\
                 print(f'Wrote {{len(data)}} row(s) starting at {c}')\n",
                p = p, s = pylit(sheet), c = pylit(cell), v = pylit(&value.to_string())
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        "locate-cell" => {
            let sheet = params.get("sheet").and_then(|v| v.as_str()).unwrap_or("");
            let find = params.get("find").and_then(|v| v.as_str()).unwrap_or("");
            let script = format!(
                "from openpyxl import load_workbook\n\
                 wb = load_workbook({p}, data_only=True)\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 found = []\n\
                 for row in ws.iter_rows():\n\
                 \x20   for c in row:\n\
                 \x20       if c.value is not None and {find} in str(c.value):\n\
                 \x20           found.append(c.coordinate)\n\
                 print(', '.join(found) if found else 'not found')\n",
                p = p, s = pylit(sheet), find = pylit(find)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        "fill-cell" => {
            // Find a row by `find` (row label), then write `replace` into `cell` column.
            let sheet = params.get("sheet").and_then(|v| v.as_str()).unwrap_or("");
            let find = params.get("find").and_then(|v| v.as_str()).unwrap_or("");
            let cell = params.get("cell").and_then(|v| v.as_str()).unwrap_or("");
            let value = params.get("value").and_then(|v| v.as_str()).unwrap_or("");
            let script = format!(
                "from openpyxl import load_workbook\n\
                 from openpyxl.utils import column_index_from_string\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 target_col = column_index_from_string({cell})\n\
                 written = False\n\
                 for row in ws.iter_rows():\n\
                 \x20   first = row[0].value\n\
                 \x20   if first is not None and {find} in str(first):\n\
                 \x20       ws.cell(row=row[0].row, column=target_col, value={v})\n\
                 \x20       written = True\n\
                 \x20       break\n\
                 wb.save({p})\n\
                 print('Wrote cell' if written else 'row not found')\n",
                p = p, s = pylit(sheet), cell = pylit(cell), find = pylit(find), v = pylit(value)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        _ => Err(format!("Unknown excel action '{}'", action)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// python-docx comes with zWork's runtime; CI installs it, so only a
    /// developer machine without it skips.
    async fn has_python_docx() -> bool {
        let ok = crate::runtime::python().args(["-c", "import docx"]).output().await.map(|o| o.status.success()).unwrap_or(false);
        // The Linux CI job installs python3-docx; elsewhere a missing module skips.
        let linux_ci = cfg!(target_os = "linux") && std::env::var_os("CI").is_some();
        assert!(ok || !linux_ci, "Linux CI needs python3-docx for the Word tests");
        ok
    }

    #[tokio::test]
    async fn pylit_round_trips_quotes_backslashes_and_newlines() {
        let tricky = "line one\nline 'two'\r\nC:\\path";
        // Code points, not raw text: Windows would turn \n into \r\n on stdout.
        let (out, err, ok) = run_python(&format!("print([ord(c) for c in {}])", pylit(tricky))).await;
        assert!(ok, "{err}");
        let want: Vec<u32> = tricky.chars().map(|c| c as u32).collect();
        assert_eq!(out.trim(), format!("{want:?}"));
    }

    #[tokio::test]
    async fn word_replace_keeps_formatting_and_reaches_tables_and_headers() {
        if !has_python_docx().await {
            eprintln!("skipped: python-docx not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Contract – draft.docx");
        let path_s = path.to_string_lossy().to_string();
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
d = Document()
p = d.add_paragraph()
p.add_run('Between ')
p.add_run('Acme').bold = True
p.add_run(' Corp and you, dated ')
p.add_run('1 March').italic = True
# A field begin marker sits in its own empty run inside the match.
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
q = d.add_paragraph()
q.add_run('Acme ')
fld = OxmlElement('w:fldChar')
fld.set(qn('w:fldCharType'), 'begin')
q.add_run()._r.append(fld)
q.add_run('Corp')
d.add_table(rows=1, cols=1).cell(0, 0).text = 'Party: Acme Corp'
d.sections[0].header.paragraphs[0].text = 'Acme Corp, confidential'
d.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");

        let out = execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": "Acme Corp", "replace": "Globex Ltd"})).await;
        assert_eq!(out.as_deref(), Ok("Replaced 4 occurrence(s)"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
d = Document(P)
print([(r.text, bool(r.bold), bool(r.italic)) for r in d.paragraphs[0].runs])
print(d.paragraphs[1].text, len(d.paragraphs[1]._p.xpath('.//w:fldChar')))
print(d.tables[0].cell(0, 0).text)
print(d.sections[0].header.paragraphs[0].text)
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        // The match spanned a bold and a plain run: it takes the first run's bold,
        // and the italic date stays italic.
        assert_eq!(
            lines[0],
            "[('Between ', False, False), ('Globex Ltd', True, False), (' and you, dated ', False, False), ('1 March', False, True)]"
        );
        // The field marker inside the match survives.
        assert_eq!(lines[1], "Globex Ltd 1");
        assert_eq!(lines[2], "Party: Globex Ltd");
        assert_eq!(lines[3], "Globex Ltd, confidential");

        // Nothing to find: say so, and leave the file alone.
        let before = std::fs::read(&path).unwrap();
        let none = execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": "Initech", "replace": "x"})).await;
        assert_eq!(none.as_deref(), Ok("No matches; the file is unchanged"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // A replacement that contains the search text doesn't loop.
        let grow = execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": "Globex", "replace": "Globex Globex"})).await;
        assert_eq!(grow.as_deref(), Ok("Replaced 4 occurrence(s)"));
        assert!(execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": ""})).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
