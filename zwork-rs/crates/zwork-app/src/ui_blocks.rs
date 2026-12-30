//! Parsers for the ```ui and ```chart blocks a reply can draw, ported from the
//! React app (`UiBlock.tsx` `parseUi`, `finance/chartSpec.ts` `parseChartSpec`).

use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    pub note: Option<String>,
}

/// A place, product or person: a card with a link, its page's picture and a few facts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub title: String,
    pub text: Option<String>,
    pub meta: Option<String>,
    pub tags: Vec<String>,
    pub url: Option<String>,
}

/// One drawn piece of a ```ui block; neighbours of a kind are grouped.
#[derive(Clone, Debug, PartialEq)]
pub enum UiPart {
    Card { title: String, text: Option<String> },
    Picks(Vec<Pick>),
    Stats(Vec<Stat>),
    Table { columns: Vec<String>, rows: Vec<Vec<String>> },
    List(Vec<Item>),
    Choices(Vec<String>),
}

enum Line {
    Card(String, Option<String>),
    Pick(Pick),
    Stat(Stat),
    Table(Vec<String>),
    Row(Vec<String>),
    Item(Item),
    Choice(String),
}

/// JS `String(n)` for the numbers replies use: 1450 → "1450", 1.5 → "1.5".
fn js_num(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
        Some(f) => format!("{f}"),
        None => n.to_string(),
    }
}

/// A non-blank string (TS `str`).
fn non_blank<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    o.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

/// A non-empty array of strings or numbers, as strings (TS `strs`).
fn strs(v: Option<&Value>) -> Option<Vec<String>> {
    let a = v?.as_array().filter(|a| !a.is_empty())?;
    a.iter()
        .map(|x| match x {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(js_num(n)),
            _ => None,
        })
        .collect()
}

fn read_line(raw: &str) -> Option<Line> {
    // A line still streaming in, or one the model got wrong, doesn't parse and is dropped.
    let v: Value = serde_json::from_str(raw).ok()?;
    let o = v.as_object()?;
    let note = match o.get("note") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(js_num(n)),
        _ => None,
    };
    let owned = |s: &str| s.to_string();
    match o.get("type").and_then(Value::as_str)? {
        "card" => {
            let title = owned(non_blank(o, "title")?);
            let text = non_blank(o, "text").map(owned);
            let meta = non_blank(o, "meta").map(owned);
            let mut tags = strs(o.get("tags")).unwrap_or_default();
            tags.truncate(4);
            let web = |u: &&str| {
                let u = u.to_ascii_lowercase();
                u.starts_with("https://") || u.starts_with("http://")
            };
            let url = non_blank(o, "url").map(str::trim).filter(web).map(owned);
            Some(if meta.is_none() && tags.is_empty() && url.is_none() {
                Line::Card(title, text)
            } else {
                Line::Pick(Pick { title, text, meta, tags, url })
            })
        }
        "stat" => {
            let label = owned(non_blank(o, "label")?);
            let value = match o.get("value") {
                Some(Value::Number(n)) => js_num(n),
                _ => owned(non_blank(o, "value")?),
            };
            Some(Line::Stat(Stat { label, value, note }))
        }
        "table" => Some(Line::Table(strs(o.get("columns"))?)),
        "row" => Some(Line::Row(strs(o.get("cells"))?)),
        "item" => Some(Line::Item(Item { text: owned(non_blank(o, "text")?), note })),
        "choice" => Some(Line::Choice(non_blank(o, "text")?.trim().to_string())),
        _ => None,
    }
}

/// Lines in order, with neighbours of a kind grouped: stats into one row of tiles, rows under their table.
pub fn parse_ui(code: &str) -> Vec<UiPart> {
    let mut out: Vec<UiPart> = Vec::new();
    for raw in code.split('\n') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let Some(line) = read_line(raw) else { continue };
        match (line, out.last_mut()) {
            (Line::Card(title, text), _) => out.push(UiPart::Card { title, text }),
            (Line::Pick(c), Some(UiPart::Picks(v))) => v.push(c),
            (Line::Pick(c), _) => out.push(UiPart::Picks(vec![c])),
            (Line::Stat(s), Some(UiPart::Stats(v))) => v.push(s),
            (Line::Stat(s), _) => out.push(UiPart::Stats(vec![s])),
            (Line::Table(columns), _) => out.push(UiPart::Table { columns, rows: Vec::new() }),
            (Line::Row(cells), Some(UiPart::Table { rows, .. })) => rows.push(cells),
            (Line::Row(cells), _) => out.push(UiPart::Table { columns: Vec::new(), rows: vec![cells] }),
            (Line::Item(i), Some(UiPart::List(v))) => v.push(i),
            (Line::Item(i), _) => out.push(UiPart::List(vec![i])),
            (Line::Choice(t), Some(UiPart::Choices(v))) => v.push(t),
            (Line::Choice(t), _) => out.push(UiPart::Choices(vec![t])),
        }
    }
    out
}

/// A reply as text someone can paste or save: its cards, tiles, tables and
/// choices written out, not their code (`writtenOut` in UiBlock.tsx).
pub fn written_out(reply: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let fence = |l: &str| l.len() - l.trim_start().len() <= 3;
        if !(fence(line) && line.trim() == "```ui") {
            out.push(line.to_string());
            continue;
        }
        let code: Vec<&str> = lines.by_ref().take_while(|l| !(fence(l) && l.trim() == "```")).collect();
        let parts: Vec<String> = parse_ui(&code.join("\n")).iter().map(part_text).collect();
        out.push(parts.join("\n\n"));
    }
    out.join("\n")
}

fn part_text(part: &UiPart) -> String {
    let bullets = |rows: Vec<String>| rows.into_iter().map(|r| format!("- {r}")).collect::<Vec<_>>().join("\n");
    let noted = |text: String, note: &Option<String>| match note {
        Some(n) => format!("{text}, {n}"),
        None => text,
    };
    let row = |cells: &[String]| format!("| {} |", cells.join(" | "));
    match part {
        UiPart::Card { title, text } => match text {
            Some(t) => format!("**{title}**\n{t}"),
            None => format!("**{title}**"),
        },
        UiPart::Picks(v) => bullets(
            v.iter()
                .map(|c| {
                    let name = match &c.url {
                        Some(u) => format!("[{}]({u})", c.title),
                        None => c.title.clone(),
                    };
                    let tags = (!c.tags.is_empty()).then(|| c.tags.join(", "));
                    [Some(name), c.meta.clone(), c.text.clone(), tags].into_iter().flatten().collect::<Vec<_>>().join(". ")
                })
                .collect(),
        ),
        UiPart::Stats(v) => bullets(v.iter().map(|s| noted(format!("{}: {}", s.label, s.value), &s.note)).collect()),
        UiPart::List(v) => bullets(v.iter().map(|i| noted(i.text.clone(), &i.note)).collect()),
        UiPart::Choices(v) => bullets(v.clone()),
        UiPart::Table { columns, rows } => {
            let head = [row(columns), row(&vec!["---".to_string(); columns.len()])];
            let head = head.into_iter().filter(|_| !columns.is_empty());
            head.chain(rows.iter().map(|r| row(r))).collect::<Vec<_>>().join("\n")
        }
    }
}

// ---------------------------------------------------------------------------
// ```chart
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartType {
    Line,
    Bar,
    Area,
    Donut,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartSpec {
    pub kind: ChartType,
    pub title: Option<String>,
    /// The x key, for the table header.
    pub x: String,
    pub series: Vec<String>,
    pub unit: Option<String>,
    /// Row labels (the x value of each row).
    pub labels: Vec<String>,
    /// `values[row][series]`; `None` is a gap.
    pub values: Vec<Vec<Option<f64>>>,
}

/// Five validated colours (`chart_1..5`); more series would have to repeat one.
pub const MAX_SERIES: usize = 5;
pub const MAX_ROWS: usize = 500;

/// Numbers, or strings like "1,450" / "$12" / "12%" (TS `num`).
fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) if !s.trim().is_empty() => {
            let cleaned: String = s.chars().filter(|c| !matches!(c, ',' | '$' | '€' | '£' | '%') && !c.is_whitespace()).collect();
            // JS Number("") is 0.
            if cleaned.is_empty() {
                return Some(0.0);
            }
            cleaned.parse::<f64>().ok().filter(|f| f.is_finite())
        }
        _ => None,
    }
}

fn label_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => js_num(n),
        Some(other) => other.to_string(),
    }
}

/// The spec for a complete, drawable block, or None: not JSON, or JSON that
/// can't be drawn (no rows, no numbers, unknown chart type).
pub fn parse_chart_spec(code: &str) -> Option<ChartSpec> {
    let s: Value = serde_json::from_str(code).ok()?;
    let o = s.as_object()?;
    let x = o.get("x")?.as_str()?.to_string();
    let kind = match o.get("type") {
        None | Some(Value::Null) => ChartType::Line,
        Some(t) => match label_of(Some(t)).to_lowercase().as_str() {
            "line" => ChartType::Line,
            "bar" => ChartType::Bar,
            "area" => ChartType::Area,
            "donut" | "pie" => ChartType::Donut,
            _ => return None,
        },
    };
    let series: Vec<String> = match o.get("series")? {
        Value::String(k) => vec![k.clone()],
        Value::Array(a) if !a.is_empty() => a.iter().map(|k| k.as_str().map(str::to_string)).collect::<Option<_>>()?,
        _ => return None,
    };
    let data = o.get("data")?.as_array()?;
    if data.is_empty() || data.len() > MAX_ROWS || !data.iter().all(Value::is_object) {
        return None;
    }
    let keys: Vec<String> = series.into_iter().take(if kind == ChartType::Donut { 1 } else { MAX_SERIES }).collect();
    let mut labels: Vec<String> = data.iter().map(|r| label_of(r.get(&x))).collect();
    let mut values: Vec<Vec<Option<f64>>> =
        data.iter().map(|r| keys.iter().map(|k| num(r.get(k))).collect()).collect();
    // Every series needs at least one number, or there is nothing to draw.
    if !(0..keys.len()).all(|si| values.iter().any(|r| r[si].is_some())) {
        return None;
    }
    if kind == ChartType::Donut {
        let mut slices: Vec<(String, f64)> = labels
            .into_iter()
            .zip(values)
            .filter_map(|(l, r)| r[0].filter(|v| *v > 0.0).map(|v| (l, v)))
            .collect();
        if slices.is_empty() {
            return None;
        }
        // Past five slices the colours run out and slivers can't be read: fold the smallest into "Other".
        if slices.len() > MAX_SERIES {
            slices.sort_by(|a, b| b.1.total_cmp(&a.1));
            let rest: f64 = slices[MAX_SERIES - 1..].iter().map(|s| s.1).sum();
            slices.truncate(MAX_SERIES - 1);
            slices.push(("Other".into(), rest));
        }
        labels = slices.iter().map(|s| s.0.clone()).collect();
        values = slices.iter().map(|s| vec![Some(s.1)]).collect();
    }
    let title = o.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let unit = o.get("unit").and_then(Value::as_str).filter(|u| u.encode_utf16().count() <= 6).map(str::to_string);
    Some(ChartSpec { kind, title, x, series: keys, unit, labels, values })
}

/// en-US grouping with at most `digits` decimals and no trailing zeros.
fn group(a: f64, digits: usize) -> String {
    let s = format!("{a:.digits$}");
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let frac = frac.trim_end_matches('0');
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

fn unit_parts(unit: Option<&str>) -> (&str, &str) {
    let u = unit.unwrap_or("");
    match u.chars().next() {
        Some(c @ ('$' | '€' | '£' | '¥')) => u.split_at(c.len_utf8()),
        _ => ("", u),
    }
}

/// A value with the spec's unit, in full: "$" and 1450 → "$1,450"; "%" and 12.5 → "12.5%".
pub fn format_value(v: f64, unit: Option<&str>) -> String {
    let (pre, suf) = unit_parts(unit);
    let a = v.abs();
    let n = group(a, if a < 10.0 { 2 } else if a < 1000.0 { 1 } else { 0 });
    // A word unit gets a space ("12 kWh"); a symbol or one letter doesn't ("12%", "$391B").
    let space = if suf.chars().count() > 1 && suf.starts_with(|c: char| c.is_ascii_alphabetic()) { " " } else { "" };
    format!("{}{pre}{n}{space}{suf}", if v < 0.0 { "−" } else { "" })
}

/// Short axis label: "$1.5K", "12%".
pub fn format_tick(v: f64, unit: Option<&str>) -> String {
    let (pre, suf) = unit_parts(unit);
    let a = v.abs();
    let n = if a >= 1e12 {
        format!("{:.2}T", a / 1e12)
    } else if a >= 1e9 {
        format!("{:.2}B", a / 1e9)
    } else if a >= 1e6 {
        format!("{:.2}M", a / 1e6)
    } else if a >= 1e4 {
        format!("{:.1}K", a / 1e3)
    } else if a.fract() == 0.0 {
        group(a, 0)
    } else {
        format!("{a:.2}")
    };
    format!("{}{pre}{n}{suf}", if v < 0.0 { "−" } else { "" })
}

/// Round-number ticks (1, 2, 2.5 or 5 × 10ⁿ apart) covering lo..hi; bars and areas always include zero.
pub fn nice_ticks(mut lo: f64, mut hi: f64, zero: bool) -> Vec<f64> {
    // Values too large to subtract (about 1e308) give an infinite step; callers need at least one tick.
    if !(hi - lo).is_finite() {
        return vec![lo, hi];
    }
    if zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if lo == hi {
        hi = lo + 1.0;
        if !zero {
            lo -= 1.0;
        }
    }
    let raw = (hi - lo) / 5.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().find(|m| m * mag >= raw).unwrap_or(10.0) * mag;
    let mut ticks = Vec::new();
    let mut v = (lo / step).floor() * step;
    while v < hi + step - 1e-9 && ticks.len() < 20 {
        ticks.push((v * 1e10).round() / 1e10);
        v += step;
    }
    if ticks.is_empty() {
        ticks.push(lo);
    }
    ticks
}

/// "netIncome" / "net_income" → "Net income", for legends when the model sends raw keys.
pub fn series_label(k: &str) -> String {
    let mut spaced = String::new();
    let mut prev_lower = false;
    for c in k.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            spaced.push(' ');
        }
        prev_lower = c.is_ascii_lowercase();
        spaced.push(if c == '_' || c == '-' { ' ' } else { c });
    }
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut cs = words.chars();
    cs.next().map(|f| f.to_uppercase().chain(cs).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_products_and_people_share_a_row_and_plain_cards_do_not() {
        let src = r#"{"type":"card","title":"The Middle House","url":"https://hotel.example/a","meta":"Jing'an, 4.7 stars","tags":["Pool",24],"text":"Quiet"}
{"type":"card","title":"Bund Hotel","meta":"$180"}
{"type":"card","title":"My tip","text":"Book early"}
{"type":"card","title":"Trap","url":"javascript:alert(1)"}"#;
        assert_eq!(
            parse_ui(src),
            vec![
                UiPart::Picks(vec![
                    Pick {
                        title: "The Middle House".into(),
                        text: Some("Quiet".into()),
                        meta: Some("Jing'an, 4.7 stars".into()),
                        tags: vec!["Pool".into(), "24".into()],
                        url: Some("https://hotel.example/a".into()),
                    },
                    Pick { title: "Bund Hotel".into(), meta: Some("$180".into()), ..Pick::default() },
                ]),
                UiPart::Card { title: "My tip".into(), text: Some("Book early".into()) },
                UiPart::Card { title: "Trap".into(), text: None },
            ]
        );
    }

    #[test]
    fn a_copied_reply_has_words_and_links_instead_of_code() {
        let reply = r#"Two hotels:
```ui
{"type":"card","title":"The Middle House","url":"https://hotel.example/a","meta":"$310","tags":["Pool","Gym"]}
{"type":"card","title":"Lane 88","text":"No website"}
{"type":"stat","label":"Nights","value":3,"note":"in May"}
{"type":"table","columns":["Day","Plan"]}
{"type":"row","cells":["Mon","Arrive"]}
{"type":"choice","text":"Book it"}
```
```js
let ui = 1;
```"#;
        assert_eq!(
            written_out(reply),
            "Two hotels:\n- [The Middle House](https://hotel.example/a). $310. Pool, Gym\n\n**Lane 88**\nNo website\n\n- Nights: 3, in May\n\n| Day | Plan |\n| --- | --- |\n| Mon | Arrive |\n\n- Book it\n```js\nlet ui = 1;\n```"
        );
    }

    #[test]
    fn ui_parses_each_type_and_groups_neighbours() {
        let src = r#"{"type":"stat","label":"Spent","value":1450,"note":"this month"}
{"type":"stat","label":"Left","value":"$550"}
{"type":"card","title":"Rent","text":"Due on the 1st"}
{"type":"table","columns":["Item","Cost"]}
{"type":"row","cells":["Rent",1450]}
{"type":"row","cells":["Food","$500"]}
{"type":"item","text":"Cancel gym","note":12}
{"type":"item","text":"Cook more"}
{"type":"choice","text":" Show me more "}
{"type":"choice","text":"Done"}"#;
        let parts = parse_ui(src);
        assert_eq!(parts.len(), 5, "{parts:?}");
        assert_eq!(
            parts[0],
            UiPart::Stats(vec![
                Stat { label: "Spent".into(), value: "1450".into(), note: Some("this month".into()) },
                Stat { label: "Left".into(), value: "$550".into(), note: None },
            ])
        );
        assert_eq!(parts[1], UiPart::Card { title: "Rent".into(), text: Some("Due on the 1st".into()) });
        assert_eq!(
            parts[2],
            UiPart::Table {
                columns: vec!["Item".into(), "Cost".into()],
                rows: vec![vec!["Rent".into(), "1450".into()], vec!["Food".into(), "$500".into()]],
            }
        );
        assert_eq!(
            parts[3],
            UiPart::List(vec![
                Item { text: "Cancel gym".into(), note: Some("12".into()) },
                Item { text: "Cook more".into(), note: None },
            ])
        );
        assert_eq!(parts[4], UiPart::Choices(vec!["Show me more".into(), "Done".into()]));
    }

    #[test]
    fn ui_skips_unfinished_last_line_and_bad_lines() {
        let src = "{\"type\":\"card\",\"title\":\"A\"}\nnot json\n{\"type\":\"nope\"}\n{\"type\":\"card\",\"title\":\"  \"}\n[1,2]\n{\"type\":\"choice\",\"text\":\"Yes\"}\n{\"type\":\"choice\",\"te";
        let parts = parse_ui(src);
        assert_eq!(
            parts,
            vec![UiPart::Card { title: "A".into(), text: None }, UiPart::Choices(vec!["Yes".into()])]
        );
        assert!(parse_ui("{\"type\":\"stat\"").is_empty());
    }

    #[test]
    fn ui_row_without_table_starts_one() {
        let parts = parse_ui("{\"type\":\"row\",\"cells\":[\"a\",\"b\"]}");
        assert_eq!(parts, vec![UiPart::Table { columns: vec![], rows: vec![vec!["a".into(), "b".into()]] }]);
    }

    #[test]
    fn chart_parses_bar_with_string_numbers() {
        let s = parse_chart_spec(
            r#"{"type":"bar","x":"item","series":["usd"],"unit":"$","data":[{"item":"Rent","usd":1450},{"item":"Food","usd":"1,200"},{"item":"Gym"}]}"#,
        )
        .unwrap();
        assert_eq!(s.kind, ChartType::Bar);
        assert_eq!(s.labels, vec!["Rent", "Food", "Gym"]);
        assert_eq!(s.values, vec![vec![Some(1450.0)], vec![Some(1200.0)], vec![None]]);
        assert_eq!(format_value(1450.0, s.unit.as_deref()), "$1,450");
    }

    #[test]
    fn chart_types_and_defaults() {
        let line = parse_chart_spec(r#"{"x":"m","series":"v","data":[{"m":"Jan","v":1}]}"#).unwrap();
        assert_eq!(line.kind, ChartType::Line);
        let area = parse_chart_spec(r#"{"type":"AREA","x":"m","series":["a","b"],"data":[{"m":1,"a":1,"b":2}]}"#).unwrap();
        assert_eq!(area.kind, ChartType::Area);
        assert_eq!(area.labels, vec!["1"]);
        let pie = parse_chart_spec(r#"{"type":"pie","x":"k","series":["v","w"],"data":[{"k":"a","v":1},{"k":"b","v":0}]}"#).unwrap();
        assert_eq!(pie.kind, ChartType::Donut);
        assert_eq!(pie.series, vec!["v"]);
        assert_eq!(pie.labels, vec!["a"], "non-positive slices are dropped");
    }

    #[test]
    fn donut_folds_small_slices_into_other() {
        let data: Vec<String> = (1..=7).map(|i| format!(r#"{{"k":"s{i}","v":{i}}}"#)).collect();
        let s = parse_chart_spec(&format!(r#"{{"type":"donut","x":"k","series":["v"],"data":[{}]}}"#, data.join(","))).unwrap();
        assert_eq!(s.labels, vec!["s7", "s6", "s5", "s4", "Other"]);
        assert_eq!(s.values[4], vec![Some(6.0)]);
    }

    #[test]
    fn chart_rejects_what_cannot_be_drawn() {
        for bad in [
            "{\"type\":\"bar\",\"x\":\"a\"",
            "not json",
            r#"{"type":"scatter","x":"a","series":["v"],"data":[{"a":"x","v":1}]}"#,
            r#"{"type":"bar","series":["v"],"data":[{"a":"x","v":1}]}"#,
            r#"{"type":"bar","x":"a","series":["v"],"data":[]}"#,
            r#"{"type":"bar","x":"a","series":["v"],"data":[{"a":"x","v":"n/a"}]}"#,
            r#"{"type":"bar","x":"a","series":[],"data":[{"a":"x","v":1}]}"#,
        ] {
            assert!(parse_chart_spec(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn formats_values_and_labels() {
        assert_eq!(format_value(12.5, Some("%")), "12.5%");
        assert_eq!(format_value(-3.456, None), "−3.46");
        assert_eq!(format_value(12.0, Some("kWh")), "12 kWh");
        assert_eq!(format_value(1234567.0, Some("$B")), "$1,234,567B");
        assert_eq!(format_tick(1500.0, Some("$")), "$1,500");
        assert!(!nice_ticks(-1e308, 1e308, true).is_empty());
        assert_eq!(format_tick(15000.0, Some("$")), "$15.0K");
        assert_eq!(nice_ticks(0.0, 1450.0, true), vec![0.0, 500.0, 1000.0, 1500.0]);
        assert_eq!(nice_ticks(-3.0, 7.0, false), vec![-4.0, -2.0, 0.0, 2.0, 4.0, 6.0, 8.0]);
        assert_eq!(series_label("netIncome"), "Net income");
        assert_eq!(series_label("net_income"), "Net income");
    }
}
