//! `desktop_office` tool — semantic Word (.docx), Excel (.xlsx) and PowerPoint (.pptx) editing
//! without a GUI. Shells out to Python (`python-docx` / `openpyxl`) since there
//! is no pure-Rust equivalent and the export handlers already rely on the same
//! libs. Mirrors the Python `dctl_office` action set.

use serde_json::Value;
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

/// The value of `value` as text: models send numbers as JSON numbers too.
/// Missing is an error, not an empty cell; "" clears the cell on purpose.
fn value_text(params: &Value) -> Result<String, String> {
    match params.get("value") {
        Some(Value::String(s)) => Ok(s.clone()),
        None | Some(Value::Null) => Err(MISSING_VALUE.to_string()),
        Some(v) => Ok(v.to_string()),
    }
}

const MISSING_VALUE: &str = "Missing 'value': what to write. To clear a cell on purpose, send an empty string \"\"";
/// write-range takes rows, so its hint shows how to blank cells in that shape.
const MISSING_ROWS: &str = "Missing 'value': the rows to write, like [[\"Rent\", 1200]]. To clear cells on purpose, send them empty, like [[\"\", \"\"]]";

/// The rows for `write-range`: `value` is a list of rows (or that list as a
/// JSON string). A row is a list of cell values, or one bare value for a
/// one-cell row. Anything else gets a plain error instead of a traceback.
fn range_rows(value: Option<&Value>) -> Result<Vec<Value>, String> {
    const SHAPE: &str = "'value' must be a list of rows, each row a list of cells, like [[\"Rent\", 1200], [\"Food\", 450]]";
    let parsed;
    let value = match value {
        Some(Value::String(s)) => {
            parsed = serde_json::from_str::<Value>(s).map_err(|_| SHAPE.to_string())?;
            &parsed
        }
        None | Some(Value::Null) => return Err(MISSING_ROWS.to_string()),
        Some(v) => v,
    };
    let rows = value.as_array().ok_or(SHAPE)?;
    let cell_ok = |c: &Value| !(c.is_object() || c.is_array());
    for (n, row) in rows.iter().enumerate() {
        let ok = match row {
            Value::Array(cells) => cells.iter().all(cell_ok),
            other => cell_ok(other),
        };
        if !ok {
            return Err(format!("{SHAPE}. Row {} isn't: a cell can hold text, a number or nothing, not a list or {{...}}", n + 1));
        }
    }
    Ok(rows.clone())
}

/// `put(cell, value)` for the Excel writes. Text that reads as a number is
/// stored as one, so SUM and friends count it: 1,200 / -4.5 / $1,200.50 /
/// 12.5% / 12.50. Currency, percent, thousands separators and typed decimal
/// places get a matching number format. These stay text: leading zeros (ZIP
/// codes, IDs), a leading + or 12+ bare digits (phone and account numbers),
/// dates, anything else. "=..." stays a formula.
const EXCEL_PUT: &str = r##"
import re
NUM = re.compile(r'([-−]?)([$€£]?)(\d{1,3}(?:,\d{3})+|\d+)(\.\d+)?(%?)')
def as_number(x):
    m = NUM.fullmatch(x.strip())
    if not m:
        return x, None
    sign, cur, whole, frac, pct = m.groups()
    digits, frac = whole.replace(',', ''), frac or ''
    if (len(digits) > 1 and digits[0] == '0') or len(digits) + max(len(frac) - 1, 0) > 15 or (cur and pct):
        return x, None
    # A long bare number is a phone, account or order number, not an amount
    # (and General format would show it as 4.47E+11).
    if len(whole) >= 12 and not (cur or pct or frac or ',' in whole):
        return x, None
    n = float(digits + frac) if frac or pct else int(digits)
    if sign:
        n = -n
    dp = '.' + '0' * (len(frac) - 1) if len(frac) > 1 else ''
    if pct:
        return round(n / 100, 15), '0' + dp + '%'
    if cur:
        return n, '"' + cur + '"#,##0' + dp
    # Keep typed decimals: 12.50 stays 12.50, version 1.10 stays 1.10.
    if len(frac) > 2:
        return n, ('#,##0' if ',' in whole else '0') + dp
    return n, ('#,##0' + dp) if ',' in whole else None
def put(c, x):
    v, fmt = as_number(x) if isinstance(x, str) else (x, None)
    c.value = v
    if fmt:
        c.number_format = fmt
"##;

/// `replace_in(paragraph)` for Word and PowerPoint: replaces F with R inside
/// the paragraph's runs so bold, italics and fonts stay put. A match split
/// across runs takes the first run's formatting. Expects F and R defined.
const REPLACE_IN: &str = r#"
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
"#;

/// Find and replace across a Word file's body, tables, headers and footers.
/// Expects P, F, R and REPLACE_IN.
const WORD_REPLACE: &str = r#"
import copy
from docx import Document
from docx.oxml.ns import qn
from docx.text.paragraph import Paragraph

d = Document(P)
parts = [d.element.body]
for s in d.sections:
    for hf in (s.header, s.footer, s.first_page_header, s.first_page_footer, s.even_page_header, s.even_page_footer):
        if not hf.is_linked_to_previous and all(hf._element is not x for x in parts):
            parts.append(hf._element)

# Line breaks in the replacement become paragraphs. They go in as a marker
# first, so a soft line break already in the text is left alone. The marker
# is a private-use character the document doesn't already contain.
used = set(F + R).union(*(set(''.join(part.xpath('.//text()'))) for part in parts))
NL = next(chr(c) for c in range(0xE000, 0xF900) if chr(c) not in used)
R = R.replace('\n', NL)

def split_lines(p):
    while True:
        runs = p.runs
        k = next((n for n, r in enumerate(runs) if NL in r.text), None)
        if k is None:
            return
        head, tail = runs[k].text.split(NL, 1)
        kids = list(p._p)
        at = kids.index(runs[k]._r)
        new = copy.deepcopy(p._p)
        p._p.addnext(new)
        # A section break belongs to the last paragraph, not to every piece.
        for sect in p._p.xpath('./w:pPr/w:sectPr'):
            sect.getparent().remove(sect)
        # Split by position: whatever sits after the run (content controls,
        # bookmarks, fields) moves to the new paragraph, so nothing is doubled.
        for el in kids[at + 1:]:
            p._p.remove(el)
        runs[k].text = head
        for el in list(new)[:at]:
            if el.tag != qn('w:pPr'):
                new.remove(el)
        p = Paragraph(new, None)
        p.runs[0].text = tail

count = 0
for p in [p for part in parts for p in part.iter(qn('w:p'))]:
    para = Paragraph(p, None)
    n = replace_in(para)
    if n and NL in R:
        split_lines(para)
    count += n
if count:
    d.save(P)
print(f'Replaced {count} occurrence(s)' if count else 'No matches; the file is unchanged')
"#;

/// Shared PowerPoint helpers: every text frame on a slide (shapes, groups,
/// table cells), and `set_text` that rewrites a frame line by line while
/// keeping each paragraph's first-run formatting.
const PPTX_COMMON: &str = r#"
import copy
from pptx import Presentation
from pptx.enum.shapes import MSO_SHAPE_TYPE, PP_PLACEHOLDER

def frames(shapes):
    for sh in shapes:
        if sh.shape_type == MSO_SHAPE_TYPE.GROUP:
            yield from frames(sh.shapes)
        elif sh.has_text_frame:
            yield sh, sh.text_frame
        elif getattr(sh, 'has_table', False) and sh.has_table:
            for cell in sh.table.iter_cells():
                yield sh, cell.text_frame

def is_title(sh):
    return sh.is_placeholder and sh.placeholder_format.type in (PP_PLACEHOLDER.TITLE, PP_PLACEHOLDER.CENTER_TITLE)

# Content (OBJECT) boxes first, then text (BODY), then a subtitle: on
# Comparison that skips the small column headings; on two columns, the left.
def body_of(slide):
    for kind in (PP_PLACEHOLDER.OBJECT, PP_PLACEHOLDER.BODY, PP_PLACEHOLDER.SUBTITLE):
        for ph in slide.placeholders:
            if ph.placeholder_format.type == kind and ph.has_text_frame:
                return ph

def save(prs):
    try:
        prs.save(P)
    except OSError as e:
        raise SystemExit(f"Couldn't save the file ({e.strerror or e}). If it's open in PowerPoint, close it and try again.")

# A replacement with line breaks: split each paragraph at the newlines in its
# runs, so every line is its own paragraph with the same bullet and level.
def split_lines(tf, p):
    while True:
        runs = p.runs
        k = next((n for n, r in enumerate(runs) if '\n' in r.text), None)
        if k is None:
            return
        head, tail = runs[k].text.split('\n', 1)
        kids = list(p._p)
        at = kids.index(runs[k]._r)
        new = copy.deepcopy(p._p)
        p._p.addnext(new)
        for el in kids[at + 1:]:
            if el.tag.split('}')[1] in ('r', 'br', 'fld'):
                p._p.remove(el)
        runs[k].text = head
        new_kids = list(new)
        for el in new_kids[:at]:
            if el.tag.split('}')[1] in ('r', 'br', 'fld'):
                new.remove(el)
        p = next(q for q in tf.paragraphs if q._p is new)
        p.runs[0].text = tail

def notes_of(slide):
    return slide.notes_slide.notes_text_frame if slide.has_notes_slide else None

def set_text(tf, text):
    text = text.replace('\r\n', '\n').replace('\r', '\n').rstrip('\n')
    lines, paras = text.split('\n'), list(tf.paragraphs)
    for k, line in enumerate(lines):
        if k < len(paras):
            p = paras[k]
        else:
            tf._txBody.append(copy.deepcopy(paras[-1]._p))
            p = tf.paragraphs[-1]
        keep = p.runs[0]._r if p.runs else None
        for el in list(p._p):
            if el.tag.split('}')[1] in ('r', 'br', 'fld') and el is not keep:
                p._p.remove(el)
        if keep is None:
            p.add_run()
        p.runs[0].text = line
    for p in paras[len(lines):]:
        tf._txBody.remove(p._p)
"#;

/// List each slide's title and text, numbered from 1. A table prints row by
/// row, cells split by |.
const PPTX_SLIDES: &str = r#"
def texts(shapes):
    for sh in shapes:
        if sh.shape_type == MSO_SHAPE_TYPE.GROUP:
            yield from texts(sh.shapes)
        elif sh.has_text_frame:
            yield sh, ' / '.join(p.text for p in sh.text_frame.paragraphs if p.text)
        elif getattr(sh, 'has_table', False) and sh.has_table:
            yield sh, ' / '.join(' | '.join(c.text.replace('\n', ' ') for c in row.cells) for row in sh.table.rows)

prs = Presentation(P)
for n, slide in enumerate(prs.slides, 1):
    print(f'Slide {n} ({slide.slide_layout.name})')
    for sh, text in texts(slide.shapes):
        if text:
            print(f'  {"Title" if is_title(sh) else sh.name}: {text}')
    notes = notes_of(slide)
    if notes is not None and notes.text:
        print('  Notes: ' + ' / '.join(p.text for p in notes.paragraphs if p.text))
if not len(prs.slides):
    print('No slides')
"#;

/// Find and replace across every slide and its speaker notes. Expects P, F,
/// R, REPLACE_IN and PPTX_COMMON.
const PPTX_REPLACE: &str = r#"
prs = Presentation(P)
count = 0
for slide in prs.slides:
    tfs = [tf for _, tf in frames(slide.shapes)]
    if notes_of(slide) is not None:
        tfs.append(notes_of(slide))
    for tf in tfs:
        for p in list(tf.paragraphs):
            n = replace_in(p)
            if n and '\n' in R:
                split_lines(tf, p)
            count += n
if count:
    save(prs)
print(f'Replaced {count} occurrence(s)' if count else 'No matches; the file is unchanged')
"#;

/// Set slide N's title and/or body text. Expects P, N, T and B (None to
/// leave that part alone) and PPTX_COMMON.
const PPTX_SET_SLIDE: &str = r#"
prs = Presentation(P)
if not 1 <= N <= len(prs.slides):
    raise SystemExit(f'There is no slide {N}: the deck has {len(prs.slides)} slide(s)')
slide = prs.slides[N - 1]
if T is not None:
    if slide.shapes.title is None:
        raise SystemExit(f'Slide {N} has no title box')
    set_text(slide.shapes.title.text_frame, T)
if B is not None:
    body = body_of(slide)
    if body is None:
        raise SystemExit(f'Slide {N} has no body text box')
    set_text(body.text_frame, B)
save(prs)
print(f'Updated slide {N}')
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
        "powerpoint" => powerpoint_action(action, params, path).await,
        "libreoffice" => {
            // LibreOffice: treat word/xlsx files the same way (python-docx /
            // openpyxl read the OOXML regardless of which suite authored them).
            let lower = path.to_lowercase();
            if lower.ends_with(".xlsx") {
                excel_action(action, params, path).await
            } else if lower.ends_with(".pptx") {
                powerpoint_action(action, params, path).await
            } else {
                word_action(action, params, path).await
            }
        }
        _ => Err(format!("Unknown office type '{}': use 'word', 'excel', 'powerpoint', or 'libreoffice'", kind)),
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
            let repl = params.get("replace").and_then(|v| v.as_str()).unwrap_or("").replace("\r\n", "\n").replace('\r', "\n");
            if find.is_empty() {
                return Err("Missing 'find' text to replace".to_string());
            }
            let script = format!("P = {p}\nF = {}\nR = {}\n{REPLACE_IN}\n{WORD_REPLACE}", pylit(find), pylit(&repl));
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        _ => Err(format!("Unknown word action '{}'", action)),
    }
}

async fn powerpoint_action(action: &str, params: &Value, path: &str) -> Result<String, String> {
    let p = pylit(path);
    let text = |key: &str| params.get(key).and_then(|v| v.as_str());
    let script = match action {
        "slides" | "read" | "inspect" => format!("P = {p}\n{PPTX_COMMON}\n{PPTX_SLIDES}"),
        "replace" => {
            let find = text("find").unwrap_or("");
            if find.is_empty() {
                return Err("Missing 'find' text to replace".to_string());
            }
            let repl = text("replace").unwrap_or("").replace("\r\n", "\n").replace('\r', "\n");
            format!("P = {p}\nF = {}\nR = {}\n{PPTX_COMMON}\n{REPLACE_IN}\n{PPTX_REPLACE}", pylit(find), pylit(&repl))
        }
        "set-slide" => {
            let n = params
                .get("index")
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
                .ok_or("Missing 'index': the slide number, from 1")?;
            let (title, body) = (text("title"), text("text"));
            if title.is_none() && body.is_none() {
                return Err("Give 'title', 'text' (the body), or both".to_string());
            }
            let opt = |v: Option<&str>| v.map(pylit).unwrap_or_else(|| "None".to_string());
            format!("P = {p}\nN = {n}\nT = {}\nB = {}\n{PPTX_COMMON}\n{PPTX_SET_SLIDE}", opt(title), opt(body))
        }
        _ => return Err(format!("Unknown powerpoint action '{}'", action)),
    };
    let (out, err, ok) = run_python(&script).await;
    if ok { Ok(out.trim_end().to_string()) } else { Err(err.trim().to_string()) }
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
            let value = value_text(params)?;
            let script = format!(
                "{EXCEL_PUT}\n\
                 from openpyxl import load_workbook\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 put(ws[{c}], {v})\n\
                 wb.save({p})\n\
                 print('Wrote cell ' + {c})\n",
                p = p, s = pylit(sheet), c = pylit(cell), v = pylit(&value)
            );
            let (out, err, ok) = run_python(&script).await;
            if ok { Ok(out.trim().to_string()) } else { Err(err) }
        }
        "write-range" | "fill-table" => {
            // `value` holds a JSON array-of-arrays; write it starting at `cell`.
            let sheet = params.get("sheet").and_then(|v| v.as_str()).unwrap_or("");
            let cell = params.get("cell").and_then(|v| v.as_str()).unwrap_or("A1");
            let value = Value::Array(range_rows(params.get("value"))?);
            let script = format!(
                "{EXCEL_PUT}\n\
                 import json\n\
                 from openpyxl import load_workbook\n\
                 from openpyxl.utils import range_boundaries\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 data = json.loads({v})\n\
                 min_col, min_row, _, _ = range_boundaries({c} + ':' + {c})\n\
                 for ri, row in enumerate(data):\n\
                 \x20   for ci, val in enumerate(row if isinstance(row, list) else [row]):\n\
                 \x20       put(ws.cell(row=min_row+ri, column=min_col+ci), val)\n\
                 wb.save({p})\n\
                 print(f'Wrote {{len(data)}} row(s) starting at ' + {c})\n",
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
            let value = value_text(params)?;
            let script = format!(
                "{EXCEL_PUT}\n\
                 from openpyxl import load_workbook\n\
                 from openpyxl.utils import column_index_from_string\n\
                 wb = load_workbook({p})\n\
                 ws = wb[{s}] if {s} else wb.active\n\
                 target_col = column_index_from_string({cell})\n\
                 written = False\n\
                 for row in ws.iter_rows():\n\
                 \x20   first = row[0].value\n\
                 \x20   if first is not None and {find} in str(first):\n\
                 \x20       put(ws.cell(row=row[0].row, column=target_col), {v})\n\
                 \x20       written = True\n\
                 \x20       break\n\
                 wb.save({p})\n\
                 print('Wrote cell' if written else 'row not found')\n",
                p = p, s = pylit(sheet), cell = pylit(cell), find = pylit(find), v = pylit(&value)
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
    use serde_json::json;

    /// python-docx, openpyxl and python-pptx come with zWork's runtime; CI installs them,
    /// so only a developer machine without them skips.
    async fn has_module(module: &str) -> bool {
        let ok = crate::runtime::python().args(["-c", &format!("import {module}")]).output().await.map(|o| o.status.success()).unwrap_or(false);
        // The Linux CI job installs these; elsewhere a missing module skips.
        let linux_ci = cfg!(target_os = "linux") && std::env::var_os("CI").is_some();
        assert!(ok || !linux_ci, "Linux CI needs python3-{module} for the office tests");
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
        if !has_module("docx").await {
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

    #[tokio::test]
    async fn word_replace_turns_line_breaks_into_paragraphs() {
        if !has_module("docx").await {
            eprintln!("skipped: python-docx not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Letter.docx");
        let path_s = path.to_string_lossy().to_string();
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
d = Document()
p = d.add_paragraph(style='List Bullet')
p.add_run('Next: ')
r = p.add_run('TBD'); r.bold = True
r = p.add_run(' (owner)'); r.italic = True
q = d.add_paragraph('Line one')
q.runs[0].add_break()
q.runs[0].add_text('line two TBD')
d.add_paragraph('Last')
d.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");
        let out = execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": "TBD", "replace": "hire\r\nlaunch\nreview"})).await;
        assert_eq!(out.as_deref(), Ok("Replaced 2 occurrence(s)"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
d = Document(P)
ps = d.paragraphs
print([(p.text, p.style.name) for p in ps])
print([[(r.text, bool(r.bold), bool(r.italic)) for r in p.runs] for p in ps[:3]])
print(len(d.sections), '' in d.element.xml)
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        // Each line is its own paragraph in the same style; the soft line break
        // that was already there stays a line break.
        assert_eq!(
            lines[0],
            "[('Next: hire', 'List Bullet'), ('launch', 'List Bullet'), ('review (owner)', 'List Bullet'), \
             ('Line one\\nline two hire', 'Normal'), ('launch', 'Normal'), ('review', 'Normal'), ('Last', 'Normal')]"
        );
        assert_eq!(
            lines[1],
            "[[('Next: ', False, False), ('hire', True, False)], [('launch', True, False)], [('review', True, False), (' (owner)', False, True)]]"
        );
        assert_eq!(lines[2], "1 False");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn word_replace_split_keeps_bookmarks_controls_and_private_chars_once() {
        if !has_module("docx").await {
            eprintln!("skipped: python-docx not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Form.docx");
        let path_s = path.to_string_lossy().to_string();
        // Para 1: a bookmark around TBD, then a content control after it.
        // Para 2: the user's own U+E000 character (an icon font glyph).
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
from docx.oxml import parse_xml
from docx.oxml.ns import nsdecls
d = Document()
p = d.add_paragraph()
p.add_run('Owner: ')
p._p.append(parse_xml('<w:bookmarkStart %s w:id="7" w:name="owner"/>' % nsdecls('w')))
p.add_run('TBD')
p._p.append(parse_xml('<w:bookmarkEnd %s w:id="7"/>' % nsdecls('w')))
p._p.append(parse_xml('<w:sdt %s><w:sdtContent><w:r><w:t>[date]</w:t></w:r></w:sdtContent></w:sdt>' % nsdecls('w')))
p.add_run(' end')
d.add_paragraph('icon  here TBD')
d.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");
        let out = execute(&json!({"type": "word", "action": "replace", "path": path_s, "find": "TBD", "replace": "Ana\nBo"})).await;
        assert_eq!(out.as_deref(), Ok("Replaced 2 occurrence(s)"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from docx import Document
from docx.oxml.ns import qn
d = Document(P)
body = d.element.body
print([''.join(p.xpath('.//w:t/text()')) for p in body.iter(qn('w:p'))])
print(len(body.findall('.//' + qn('w:sdt'))), [b.get(qn('w:id')) for b in body.iter(qn('w:bookmarkStart'))], [b.get(qn('w:id')) for b in body.iter(qn('w:bookmarkEnd'))])
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[0], "['Owner: Ana', 'Bo[date] end', 'icon \\ue000 here Ana', 'Bo']");
        assert_eq!(lines[1], "1 ['7'] ['7']");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn powerpoint_lists_replaces_and_sets_slides_keeping_formatting() {
        if !has_module("pptx").await {
            eprintln!("skipped: python-pptx not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Q3 review – Acme.pptx");
        let path_s = path.to_string_lossy().to_string();
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from pptx import Presentation
from pptx.util import Pt, Inches
prs = Presentation()
s1 = prs.slides.add_slide(prs.slide_layouts[0])
s1.shapes.title.text = 'Acme Corp Q3 review'
s1.placeholders[1].text = 'Prepared for Acme Corp'
s2 = prs.slides.add_slide(prs.slide_layouts[1])
s2.shapes.title.text = 'Highlights'
tf = s2.placeholders[1].text_frame
p = tf.paragraphs[0]
r = p.add_run(); r.text = 'Revenue up at '
r = p.add_run(); r.text = 'Acme'; r.font.bold = True; r.font.size = Pt(28)
r = p.add_run(); r.text = ' Corp'
r = p.add_run(); r.text = ' this quarter'; r.font.italic = True
q = tf.add_paragraph(); q.text = 'Hiring paused'; q.level = 1; q.runs[0].font.size = Pt(18)
t = s2.shapes.add_table(1, 2, Inches(1), Inches(5), Inches(4), Inches(1)).table
t.cell(0, 0).text = 'Client'; t.cell(0, 1).text = 'Acme Corp'
g = s2.shapes.add_group_shape()
g.shapes.add_textbox(Inches(6), Inches(6), Inches(2), Inches(1)).text_frame.text = 'Acme Corp logo'
s2.notes_slide.notes_text_frame.text = 'Thank Acme Corp'
prs.slides.add_slide(prs.slide_layouts[5]).shapes.title.text = 'Questions'
s4 = prs.slides.add_slide(prs.slide_layouts[4])
s4.placeholders[1].text = 'Before'
s4.placeholders[3].text = 'After'
prs.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");
        let pp = |action: &str, extra: Value| {
            let mut v = json!({"type": "powerpoint", "action": action, "path": path_s});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };

        let slides = execute(&pp("slides", json!({}))).await.unwrap();
        assert!(slides.starts_with("Slide 1 (Title Slide)\n  Title: Acme Corp Q3 review\n"), "{slides}");
        for want in [
            "Slide 2 (Title and Content)",
            "Revenue up at Acme Corp this quarter / Hiring paused",
            "Client | Acme Corp",
            "Acme Corp logo",
            "  Notes: Thank Acme Corp",
            "Slide 3 (Title Only)\n  Title: Questions",
        ] {
            assert!(slides.contains(want), "missing {want:?} in:\n{slides}");
        }
        // libreoffice routes .pptx here too, whatever the extension's case.
        let upper = dir.join("COPY.PPTX");
        std::fs::copy(&path, &upper).unwrap();
        let via_lo = execute(&json!({"type": "libreoffice", "action": "slides", "path": upper.to_string_lossy()})).await;
        assert_eq!(via_lo.unwrap(), slides);

        // Title, subtitle, split bold run, table cell, grouped text box, notes.
        let out = execute(&pp("replace", json!({"find": "Acme Corp", "replace": "Globex Ltd"}))).await;
        assert_eq!(out.as_deref(), Ok("Replaced 6 occurrence(s)"));
        let before = std::fs::read(&path).unwrap();
        let none = execute(&pp("replace", json!({"find": "Initech", "replace": "x"}))).await;
        assert_eq!(none.as_deref(), Ok("No matches; the file is unchanged"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(execute(&pp("replace", json!({"find": ""}))).await.is_err());
        // The match spanned a bold 28pt run and a plain one: it takes the first
        // run's formatting, and the italic run after it stays italic.
        let runs = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from pptx import Presentation
p = Presentation(P).slides[1].placeholders[1].text_frame.paragraphs[0]
print([(r.text, r.font.bold, r.font.italic, r.font.size.pt if r.font.size else None) for r in p.runs])
"#
        );
        let (got, err, ok) = run_python(&runs).await;
        assert!(ok, "{err}");
        assert_eq!(
            got.trim(),
            "[('Revenue up at ', None, None, None), ('Globex Ltd', True, None, 28.0), ('', None, None, None), (' this quarter', None, True, None)]"
        );

        // Slide 2: new title, and three bullets where there were two.
        let out = execute(&pp("set-slide", json!({"index": 2, "title": "Q3 at a glance", "text": "Revenue up 12%\nHiring resumes\nNew office"}))).await;
        assert_eq!(out.as_deref(), Ok("Updated slide 2"));
        // Slide 1: subtitle only, from two lines down to one; the title stays.
        let out = execute(&pp("set-slide", json!({"index": 1, "text": "Board meeting"}))).await;
        assert_eq!(out.as_deref(), Ok("Updated slide 1"));
        // Comparison layout: the body is the left content column, not the small
        // "Before" heading. Windows line endings and a trailing newline don't
        // leave stray characters or an empty bullet; index may come as a string.
        let out = execute(&pp("set-slide", json!({"index": "4", "text": "Slow\r\nManual\n"}))).await;
        assert_eq!(out.as_deref(), Ok("Updated slide 4"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from pptx import Presentation
prs = Presentation(P)
s1, s2 = prs.slides[0], prs.slides[1]
print(s1.shapes.title.text_frame.text, '|', s1.placeholders[1].text_frame.text)
print(s2.shapes.title.text_frame.text)
body = s2.placeholders[1].text_frame
print([(p.text, p.level, len(p.runs)) for p in body.paragraphs])
print([(p.runs[0].font.bold, p.runs[0].font.size.pt if p.runs[0].font.size else None) for p in body.paragraphs])
print(s2.notes_slide.notes_text_frame.text)
s4 = prs.slides[3]
print([(ph.placeholder_format.idx, [p.text for p in ph.text_frame.paragraphs]) for ph in s4.placeholders if ph.placeholder_format.idx])
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[0], "Globex Ltd Q3 review | Board meeting");
        assert_eq!(lines[1], "Q3 at a glance");
        // Each line keeps its paragraph's level and first-run formatting; the extra
        // line copies the last paragraph.
        assert_eq!(lines[2], "[('Revenue up 12%', 0, 1), ('Hiring resumes', 1, 1), ('New office', 1, 1)]");
        assert_eq!(lines[3], "[(None, None), (None, 18.0), (None, 18.0)]");
        assert_eq!(lines[4], "Thank Globex Ltd");
        assert_eq!(lines[5], "[(1, ['Before']), (2, ['Slow', 'Manual']), (3, ['After']), (4, [''])]");

        let errs = [
            (json!({"index": 9, "title": "x"}), "There is no slide 9: the deck has 4 slide(s)"),
            (json!({"index": 3, "text": "x"}), "Slide 3 has no body text box"),
            (json!({"index": 2}), "Give 'title', 'text' (the body), or both"),
        ];
        for (extra, want) in errs {
            assert_eq!(execute(&pp("set-slide", extra)).await, Err(want.to_string()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn excel_writes_numbers_as_numbers_so_totals_count_them() {
        if !has_module("openpyxl").await {
            eprintln!("skipped: openpyxl not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Budget 2026.xlsx");
        let path_s = path.to_string_lossy().to_string();
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from openpyxl import Workbook
wb = Workbook()
ws = wb.active
ws['A1'], ws['B1'] = 'Rent', 1000
ws['A2'] = 'Food'
ws['B3'] = '=SUM(B1:B2)'
wb.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");

        let cell = |cell: &str, value: Value| json!({"type": "excel", "action": "write-cell", "path": path_s, "cell": cell, "value": value});
        assert_eq!(execute(&cell("B2", json!("450"))).await.as_deref(), Ok("Wrote cell B2"));
        // A JSON number used to be dropped and written as an empty cell.
        execute(&cell("C1", json!(12.5))).await.unwrap();
        // Formulas stay formulas.
        execute(&cell("B4", json!("=B3*2"))).await.unwrap();
        // The model sends the range as a JSON string, as the schema says.
        let range = json!({"type": "excel", "action": "write-range", "path": path_s, "cell": "D1",
            "value": r#"[["02134", "$1,200.50", "12.5%", "1,200", "2026-03-01", "-4.5", "1234567890123456"],
                ["1.10", "12.50", "447700900123", "−4.5"], "a lone value"]"#});
        assert_eq!(execute(&range).await.as_deref(), Ok("Wrote 3 row(s) starting at D1"));
        let fill = json!({"type": "excel", "action": "fill-cell", "path": path_s, "find": "Food", "cell": "K", "value": "75"});
        assert_eq!(execute(&fill).await.as_deref(), Ok("Wrote cell"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from openpyxl import load_workbook
ws = load_workbook(P).active
# What Excel's SUM sees: numbers count, text is skipped.
print(sum(c.value for c in (ws['B1'], ws['B2']) if c.data_type == 'n'))
for ref in ['C1', 'B3', 'B4', 'D1', 'E1', 'F1', 'G1', 'H1', 'I1', 'J1', 'D2', 'E2', 'F2', 'G2', 'D3', 'K2']:
    c = ws[ref]
    print(ref, repr(c.value), c.data_type, c.number_format)
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[0], "1450", "SUM(B1:B2) must count the written 450");
        assert_eq!(
            &lines[1..],
            [
                "C1 12.5 n General",
                "B3 '=SUM(B1:B2)' f General",
                "B4 '=B3*2' f General",
                "D1 '02134' s General",
                "E1 1200.5 n \"$\"#,##0.00",
                "F1 0.125 n 0.0%",
                "G1 1200 n #,##0",
                "H1 '2026-03-01' s General",
                "I1 -4.5 n General",
                "J1 '1234567890123456' s General",
                // Typed decimals keep their places; a long bare number stays an ID.
                "D2 1.1 n 0.00",
                "E2 12.5 n 0.00",
                "F2 '447700900123' s General",
                "G2 -4.5 n General",
                "D3 'a lone value' s General",
                "K2 75 n General",
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_rows_rejects_dicts_and_scalars_with_a_plain_message() {
        let rows = range_rows(Some(&json!(r#"[["a", 1], "lone", [null, true]]"#))).unwrap();
        assert_eq!(rows, vec![json!(["a", 1]), json!("lone"), json!([null, true])]);
        assert_eq!(range_rows(None).unwrap_err(), MISSING_ROWS);
        assert_eq!(range_rows(Some(&Value::Null)).unwrap_err(), MISSING_ROWS);
        for bad in [
            json!(5),
            json!("just text"),
            json!({"Rent": 1200}),
            json!([{"Rent": 1200}]),
            json!(r#"[{"Rent": 1200}]"#),
            json!([["a", ["nested"]]]),
            json!([["a", {"b": 1}]]),
        ] {
            let err = range_rows(Some(&bad)).unwrap_err();
            assert!(err.starts_with("'value' must be a list of rows"), "{bad}: {err}");
            assert!(!err.contains("Traceback"));
        }
        assert!(range_rows(Some(&json!([["a"], {"b": 1}]))).unwrap_err().contains("Row 2 isn't"));
    }

    #[tokio::test]
    async fn excel_write_range_bad_shapes_leave_the_file_alone() {
        if !has_module("openpyxl").await {
            eprintln!("skipped: openpyxl not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Budget.xlsx");
        let path_s = path.to_string_lossy().to_string();
        let (_, err, ok) = run_python(&format!("P = {}\nfrom openpyxl import Workbook\nWorkbook().save(P)\n", pylit(&path_s))).await;
        assert!(ok, "{err}");
        let before = std::fs::read(&path).unwrap();
        for value in [json!([{"Item": "Rent", "Cost": 1200}]), json!(42), json!("Rent")] {
            let out = execute(&json!({"type": "excel", "action": "write-range", "path": path_s, "cell": "A1", "value": value})).await;
            let err = out.unwrap_err();
            assert!(err.starts_with("'value' must be a list of rows") && !err.contains("Traceback"), "{err}");
        }
        // No `value` (or null) is a mistake, not a request to blank the cell.
        for action in ["write-cell", "write-range", "fill-cell"] {
            for args in [json!({}), json!({"value": null})] {
                let mut call = json!({"type": "excel", "action": action, "path": path_s, "cell": "A1", "find": "Rent"});
                if let Some(v) = args.get("value") { call["value"] = v.clone(); }
                let want = if action == "write-range" { MISSING_ROWS } else { MISSING_VALUE };
                assert_eq!(execute(&call).await.unwrap_err(), want, "{action} {args}");
            }
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // The write-range hint's way to clear cells works.
        let cells = format!("P = {}\nfrom openpyxl import load_workbook\nws = load_workbook(P).active\nprint([ws['A1'].value or None, ws['B1'].value or None])\n", pylit(&path_s));
        execute(&json!({"type": "excel", "action": "write-range", "path": path_s, "cell": "A1", "value": [["Rent", 1200]]})).await.unwrap();
        assert_eq!(run_python(&cells).await.0.trim(), "['Rent', 1200]");
        execute(&json!({"type": "excel", "action": "write-range", "path": path_s, "cell": "A1", "value": [["", ""]]})).await.unwrap();
        assert_eq!(run_python(&cells).await.0.trim(), "[None, None]");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn powerpoint_newlines_become_separate_paragraphs() {
        if !has_module("pptx").await {
            eprintln!("skipped: python-pptx not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zwork-office-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Plan.pptx");
        let path_s = path.to_string_lossy().to_string();
        let build = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from pptx import Presentation
from pptx.util import Pt
prs = Presentation()
s = prs.slides.add_slide(prs.slide_layouts[1])
s.shapes.title.text = 'Plan'
tf = s.placeholders[1].text_frame
p = tf.paragraphs[0]
p.level = 1
r = p.add_run(); r.text = 'Next: '
r = p.add_run(); r.text = 'TBD'; r.font.bold = True; r.font.size = Pt(20)
r = p.add_run(); r.text = ' (owner)'; r.font.italic = True
tf.add_paragraph().text = 'Last line'
prs.save(P)
"#
        );
        let (_, err, ok) = run_python(&build).await;
        assert!(ok, "{err}");
        let pp = |action: &str, extra: Value| {
            let mut v = json!({"type": "powerpoint", "action": action, "path": path_s});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        // Windows line endings count too; three lines from one match.
        let out = execute(&pp("replace", json!({"find": "TBD", "replace": "hire\r\nlaunch\nreview"}))).await;
        assert_eq!(out.as_deref(), Ok("Replaced 1 occurrence(s)"));
        let out = execute(&pp("set-slide", json!({"index": 1, "title": "Plan\nfor Q4"}))).await;
        assert_eq!(out.as_deref(), Ok("Updated slide 1"));

        let check = format!(
            "P = {}\n{}",
            pylit(&path_s),
            r#"
from pptx import Presentation
s = Presentation(P).slides[0]
body = s.placeholders[1].text_frame
print([(p.text, p.level) for p in body.paragraphs])
print([[(r.text, r.font.bold, r.font.italic) for r in p.runs] for p in body.paragraphs[:3]])
print([p.text for p in s.shapes.title.text_frame.paragraphs])
print(any('\n' in r.text for p in body.paragraphs for r in p.runs))
"#
        );
        let (got, err, ok) = run_python(&check).await;
        assert!(ok, "{err}");
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[0], "[('Next: hire', 1), ('launch', 1), ('review (owner)', 1), ('Last line', 0)]");
        // Each piece keeps the run it came from: bold for the replacement, italic after it.
        assert_eq!(
            lines[1],
            "[[('Next: ', None, None), ('hire', True, None)], [('launch', True, None)], [('review', True, None), (' (owner)', None, True)]]"
        );
        assert_eq!(lines[2], "['Plan', 'for Q4']");
        assert_eq!(lines[3], "False");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
