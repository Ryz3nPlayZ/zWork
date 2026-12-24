//! A reader for Home widget specs in OpenUI Lang (openui.com, MIT), ported from
//! the React app's `today/genuiSpec.ts`: one `name = value` statement per line,
//! components called with positional arguments, names usable before they're
//! defined, and the page drawn from `root`.
//!
//! shortcut: only the static subset (literals, lists, objects, calls,
//! references, @ToAssistant / @OpenUrl), like the React reader. No
//! expressions, $state, Query or @Each; upgrade with the React side.

use std::collections::HashMap;

/// Name and positional props of every component. The backend's prompt
/// (`zwork-backend/src/widgets.rs` SPEC_GUIDE) and React's `WIDGET_LIBRARY`
/// list the same; the test below checks the prompt.
pub const WIDGET_LIBRARY: &[(&str, &[&str])] = &[
    ("Stack", &["children", "direction"]),
    ("Header", &["title", "subtitle"]),
    ("Metric", &["label", "value", "change"]),
    ("Text", &["text", "tone"]),
    ("List", &["items"]),
    ("Item", &["title", "detail", "meta"]),
    ("Table", &["columns", "rows"]),
    ("BarChart", &["labels", "series"]),
    ("LineChart", &["labels", "series"]),
    ("Series", &["name", "values"]),
    ("Progress", &["label", "value", "max"]),
    ("Tag", &["text"]),
    ("Buttons", &["buttons"]),
    ("Button", &["label", "action"]),
    ("Separator", &[]),
];

/// Deeper nesting reads as nothing, so a hostile spec can't overflow the stack.
const MAX_DEPTH: usize = 64;
/// A resolved widget has at most this many parts, so names used twice at every
/// level can't grow it past what Home can draw.
const MAX_NODES: usize = 5_000;

#[derive(Clone, Debug, PartialEq)]
pub enum V {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<V>),
    /// Keys lose a leading `$`, so a model-written object can't pose as a call or a reference.
    Obj(Vec<(String, V)>),
    Call { name: String, args: Vec<V> },
    Ref(String),
}

static NULL: V = V::Null;

impl V {
    /// A library component's prop by name; Null when absent.
    pub fn prop(&self, key: &str) -> &V {
        let V::Call { name, args } = self else { return &NULL };
        WIDGET_LIBRARY
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, props)| props.iter().position(|p| *p == key))
            .and_then(|i| args.get(i))
            .unwrap_or(&NULL)
    }

    /// JS `String(v)` for strings and numbers, "" otherwise (React `str`).
    pub fn text(&self) -> String {
        match self {
            V::Str(s) => s.clone(),
            V::Num(n) => js_num(*n),
            V::Bool(b) => b.to_string(),
            _ => String::new(),
        }
    }

    /// A number, or a string that is one (React `num`).
    pub fn num(&self) -> Option<f64> {
        match self {
            V::Num(n) => Some(*n).filter(|n| n.is_finite()),
            V::Str(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            _ => None,
        }
    }

    pub fn list(&self) -> &[V] {
        match self {
            V::List(l) => l,
            _ => &[],
        }
    }

    pub fn call_name(&self) -> Option<&str> {
        match self {
            V::Call { name, .. } => Some(name),
            _ => None,
        }
    }
}

/// JS `String(n)`: 1450 → "1450", 1.5 → "1.5".
pub fn js_num(n: f64) -> String {
    if n.is_infinite() {
        return if n > 0. { "Infinity" } else { "-Infinity" }.into();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Id(String),
    Comp(String),
    At(String),
    Str(String),
    Num(f64),
    P(char),
}

fn lex(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '\n' {
            out.push(Tok::P('\n'));
            i += 1;
        } else if ch == '"' || ch == '\'' {
            let mut s = String::new();
            i += 1;
            while i < c.len() && c[i] != ch {
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                    s.push(match c[i] {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                } else {
                    s.push(c[i]);
                }
                i += 1;
            }
            i += 1; // closing quote, or past the end of a half-streamed string
            out.push(Tok::Str(s));
        } else if ch.is_ascii_digit() || (ch == '-' && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            i += 1;
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
            if c.get(i) == Some(&'.') && c.get(i + 1).is_some_and(char::is_ascii_digit) {
                i += 1;
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if matches!(c.get(i), Some('e' | 'E')) {
                let mut j = i + 1;
                if matches!(c.get(j), Some('+' | '-')) {
                    j += 1;
                }
                if c.get(j).is_some_and(char::is_ascii_digit) {
                    i = j;
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let s: String = c[start..i].iter().collect();
            out.push(Tok::Num(s.parse().unwrap_or(0.0)));
        } else if ch.is_ascii_alphabetic() || matches!(ch, '_' | '@' | '$') {
            let start = i;
            let sigil = matches!(ch, '@' | '$');
            let mut j = if sigil { i + 1 } else { i };
            if !c.get(j).is_some_and(|x| x.is_ascii_alphabetic() || *x == '_') {
                i += 1;
                continue;
            }
            while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            let s: String = c[start..j].iter().collect();
            i = j;
            out.push(if ch == '@' {
                Tok::At(s)
            } else if ch.is_ascii_uppercase() {
                Tok::Comp(s)
            } else {
                Tok::Id(s)
            });
        } else if "=()[]{}:,".contains(ch) {
            out.push(Tok::P(ch));
            i += 1;
        } else {
            i += 1; // anything else is skipped, so lexing never fails
        }
    }
    out
}

struct Parser {
    toks: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }

    fn is_p(&self, ch: char) -> bool {
        self.peek() == Some(&Tok::P(ch))
    }

    fn skip_nl(&mut self) {
        while self.is_p('\n') {
            self.i += 1;
        }
    }

    /// Past the depth limit: skip to the closer that matches the opener just read.
    fn skip_nested(&mut self) {
        let mut depth = 1usize;
        while let Some(t) = self.toks.get(self.i) {
            self.i += 1;
            match t {
                Tok::P('(' | '[' | '{') => depth += 1,
                Tok::P(')' | ']' | '}') => {
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn value(&mut self, depth: usize) -> V {
        self.skip_nl();
        let Some(k) = self.toks.get(self.i).cloned() else { return V::Null };
        self.i += 1;
        let opens = matches!(k, Tok::P('[' | '{')) || (matches!(k, Tok::Comp(_) | Tok::At(_)) && self.is_p('('));
        if opens && depth >= MAX_DEPTH {
            if !matches!(k, Tok::P(_)) {
                self.i += 1; // the "(" of a call
            }
            self.skip_nested();
            return V::Null;
        }
        match k {
            Tok::Str(s) => V::Str(s),
            Tok::Num(n) => V::Num(n),
            Tok::P('[') => V::List(self.list(']', depth + 1)),
            Tok::P('{') => self.object(depth + 1),
            Tok::Comp(name) | Tok::At(name) if self.is_p('(') => {
                self.i += 1;
                V::Call { name, args: self.list(')', depth + 1) }
            }
            Tok::Id(v) | Tok::Comp(v) => match v.as_str() {
                "true" => V::Bool(true),
                "false" => V::Bool(false),
                "null" => V::Null,
                _ => V::Ref(v),
            },
            _ => V::Null,
        }
    }

    fn list(&mut self, close: char, depth: usize) -> Vec<V> {
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            match self.peek() {
                None => return out,
                Some(Tok::P(c)) if *c == close => {
                    self.i += 1;
                    return out;
                }
                Some(Tok::P(',' | ')' | ']' | '}')) => self.i += 1, // a comma, or a stray closer: drop it
                _ => out.push(self.value(depth)),
            }
        }
    }

    fn object(&mut self, depth: usize) -> V {
        let mut out: Vec<(String, V)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        loop {
            self.skip_nl();
            let Some(k) = self.toks.get(self.i).cloned() else { return V::Obj(out) };
            self.i += 1;
            let key = match k {
                Tok::P('}') => return V::Obj(out),
                Tok::P(_) => continue,
                Tok::Id(s) | Tok::Comp(s) | Tok::At(s) | Tok::Str(s) => s,
                Tok::Num(n) => js_num(n),
            };
            if self.is_p(':') {
                self.i += 1;
            }
            let key = key.strip_prefix('$').unwrap_or(&key).to_string();
            let v = self.value(depth);
            match at.get(&key) {
                Some(&i) => out[i].1 = v,
                None => {
                    at.insert(key.clone(), out.len());
                    out.push((key, v));
                }
            }
        }
    }
}

/// Reads the statements in order; an open bracket at the end (mid-stream) is closed for you.
pub fn parse(text: &str) -> Vec<(String, V)> {
    // The program may come inside a markdown fence.
    let body = match text.find("```") {
        Some(start) => {
            let rest = &text[start + 3..];
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_lowercase() || c == '-');
            let rest = rest.trim_start_matches([' ', '\t', '\r']);
            let rest = rest.strip_prefix('\n').unwrap_or(rest);
            rest.find("```").map_or(rest, |end| &rest[..end])
        }
        None => text,
    };
    let mut p = Parser { toks: lex(body), i: 0 };
    let mut stmts: Vec<(String, V)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    while p.i < p.toks.len() {
        p.skip_nl();
        let name = match p.peek() {
            Some(Tok::Id(n) | Tok::Comp(n)) if p.toks.get(p.i + 1) == Some(&Tok::P('=')) => Some(n.clone()),
            _ => None,
        };
        if let Some(name) = name {
            p.i += 2;
            let v = p.value(0);
            // A later statement with the same name wins, keeping the first one's place (JS Map.set).
            match at.get(&name) {
                Some(&i) => stmts[i].1 = v,
                None => {
                    at.insert(name.clone(), stmts.len());
                    stmts.push((name, v));
                }
            }
        }
        // Skip whatever is left of the line.
        while p.i < p.toks.len() && p.toks[p.i] != Tok::P('\n') {
            p.i += 1;
        }
    }
    stmts
}

/// Follows references from `root` (or the first component statement), with no cycles.
pub fn resolve(stmts: &[(String, V)]) -> V {
    let by_name: HashMap<&str, &V> = stmts.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let entry = if by_name.contains_key("root") {
        Some("root")
    } else {
        stmts.iter().find(|(_, v)| matches!(v, V::Call { .. })).map(|(k, _)| k.as_str())
    };
    let Some(entry) = entry else { return V::Null };
    struct Walk<'a> {
        by_name: HashMap<&'a str, &'a V>,
        seen: Vec<&'a str>,
        nodes: usize,
    }
    fn walk<'a>(v: &'a V, w: &mut Walk<'a>, depth: usize) -> V {
        // Text counts too (a part per 64 bytes of strings, names and keys), so one long piece used many times stays small.
        w.nodes += 1 + match v {
            V::Str(s) | V::Call { name: s, .. } => s.len() / 64,
            V::Obj(o) => o.iter().map(|(k, _)| k.len()).sum::<usize>() / 64,
            _ => 0,
        };
        if depth > MAX_DEPTH || w.nodes > MAX_NODES {
            return V::Null;
        }
        match v {
            V::Ref(r) => {
                // Not defined yet (still streaming) or circular: draw nothing there.
                let Some((name, target)) = w.by_name.get_key_value(r.as_str()).map(|(k, t)| (*k, *t)) else { return V::Null };
                if w.seen.contains(&name) {
                    return V::Null;
                }
                w.seen.push(name);
                let out = walk(target, w, depth + 1);
                w.seen.pop();
                out
            }
            V::List(l) => V::List(l.iter().map(|x| walk(x, w, depth + 1)).collect()),
            V::Obj(o) => V::Obj(o.iter().map(|(k, x)| (k.clone(), walk(x, w, depth + 1))).collect()),
            V::Call { name, args } => V::Call { name: name.clone(), args: args.iter().map(|x| walk(x, w, depth + 1)).collect() },
            other => other.clone(),
        }
    }
    let Some(&target) = by_name.get(entry) else { return V::Null };
    let mut w = Walk { by_name, seen: vec![entry], nodes: 0 };
    walk(target, &mut w, 1)
}

/// A bar or line chart from `labels` and `Series(name, values)`, checked the
/// way `parse_chart_spec` checks a ```chart block, so the plot code never sees
/// rows it can't draw. None means draw nothing (React's `Chart` does the same).
pub fn chart(kind: crate::ui_blocks::ChartType, labels: &V, series: &V) -> Option<crate::ui_blocks::ChartSpec> {
    let labels: Vec<String> = labels.list().iter().take(crate::ui_blocks::MAX_ROWS).map(V::text).collect();
    let mut names = Vec::new();
    let mut cols: Vec<Vec<Option<f64>>> = Vec::new();
    for s in series.list().iter().filter(|s| s.call_name() == Some("Series")).take(crate::ui_blocks::MAX_SERIES) {
        let mut col: Vec<Option<f64>> = s.prop("values").list().iter().map(V::num).collect();
        col.resize(labels.len(), None);
        // A series with no number has nothing to draw.
        if col.iter().any(Option::is_some) {
            let name = s.prop("name").text();
            names.push(if name.is_empty() { "Series".to_string() } else { name });
            cols.push(col);
        }
    }
    if labels.is_empty() || cols.is_empty() {
        return None;
    }
    let values = (0..labels.len()).map(|r| cols.iter().map(|c| c[r]).collect()).collect();
    Some(crate::ui_blocks::ChartSpec { kind, title: None, x: String::new(), series: names, unit: None, labels, values })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_blocks::ChartType;

    fn call(name: &str, args: Vec<V>) -> V {
        V::Call { name: name.into(), args }
    }
    fn s(t: &str) -> V {
        V::Str(t.into())
    }
    fn names(v: &V) -> Vec<String> {
        match v {
            V::List(l) => l.iter().flat_map(names).collect(),
            V::Call { name, args } => std::iter::once(name.clone()).chain(args.iter().flat_map(names)).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn reads_statements_in_any_order_and_starts_at_root() {
        let root = resolve(&parse(
            "root = Stack([kpi, chart])\nchart = BarChart([\"Jan\", \"Feb\"], [Series(\"Spent\", [1, 2.5])])\nkpi = Metric(\"Spent\", \"$1,240\", \"+8%\")",
        ));
        assert_eq!(names(&root), ["Stack", "Metric", "BarChart", "Series"]);
        assert_eq!(
            root.prop("children"),
            &V::List(vec![
                call("Metric", vec![s("Spent"), s("$1,240"), s("+8%")]),
                call(
                    "BarChart",
                    vec![
                        V::List(vec![s("Jan"), s("Feb")]),
                        V::List(vec![call("Series", vec![s("Spent"), V::List(vec![V::Num(1.0), V::Num(2.5)])])])
                    ]
                ),
            ])
        );
    }

    #[test]
    fn draws_a_half_streamed_program_as_far_as_it_got() {
        let root = resolve(&parse("root = Stack([kpi, list])\nkpi = Metric(\"Open\", 1"));
        assert_eq!(root, call("Stack", vec![V::List(vec![call("Metric", vec![s("Open"), V::Num(1.0)]), V::Null])]));
        assert_eq!(resolve(&parse("root = Text(\"Half a sent")), call("Text", vec![s("Half a sent")]));
    }

    #[test]
    fn survives_fences_comments_cycles_and_dollar_keys() {
        let text = "Here it is:\n```openui\n// my widget\nroot = Stack([a])\na = Stack([root])\n```";
        assert_eq!(resolve(&parse(text)), call("Stack", vec![V::List(vec![call("Stack", vec![V::List(vec![V::Null])])])]));
        let obj = resolve(&parse("root = Text({ $call: \"X\", $ref: \"root\" })"));
        assert_eq!(obj.prop("text"), &V::Obj(vec![("call".into(), s("X")), ("ref".into(), s("root"))]));
    }

    #[test]
    fn a_repeated_name_keeps_its_first_place() {
        // The first statement that is a call is the entry; redefining `a` must not move it after `b`.
        let st = parse("a = 1\nb = Text(\"b\")\na = Text(\"a\")");
        assert_eq!(st.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(resolve(&st), call("Text", vec![s("a")]));
    }

    #[test]
    fn very_deep_nesting_reads_as_nothing_instead_of_crashing() {
        let deep = format!("root = Text({}\"x\"{})", "[".repeat(100_000), "]".repeat(100_000));
        let root = resolve(&parse(&deep));
        assert_eq!(root.call_name(), Some("Text"));
        let deep_refs = (0..10_000).map(|i| format!("n{i} = Stack([n{}])", i + 1)).collect::<Vec<_>>().join("\n");
        let root = resolve(&parse(&format!("root = Stack([n0])\n{deep_refs}")));
        assert_eq!(root.call_name(), Some("Stack"));
    }

    #[test]
    fn names_used_twice_at_every_level_stay_small() {
        let chain = (0..40).map(|i| format!("a{i} = Stack([a{n}, a{n}])", n = i + 1)).collect::<Vec<_>>().join("\n");
        let start = std::time::Instant::now();
        let root = resolve(&parse(&format!("root = a0\n{chain}\na40 = Text(\"x\")")));
        fn count(v: &V) -> usize {
            1 + match v {
                V::List(l) => l.iter().map(count).sum(),
                V::Call { args, .. } => args.iter().map(count).sum(),
                _ => 0,
            }
        }
        assert!(count(&root) <= 2 * MAX_NODES, "{}", count(&root));
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn long_text_used_many_times_stays_small() {
        let refs = vec!["s"; 2_499].join(", ");
        let root = resolve(&parse(&format!("s = \"{}\"\nroot = Stack([{refs}])", "x".repeat(195_000))));
        let text: usize = root.prop("children").list().iter().map(|v| v.text().len()).sum();
        assert!(text <= 64 * MAX_NODES + 195_000, "{text}");
        // Long names and keys count the same way.
        let name = format!("X{}", "x".repeat(195_000));
        let root = resolve(&parse(&format!("c = {name}()\nroot = Stack([{}])", vec!["c"; 2_499].join(", "))));
        assert!(root.prop("children").list().iter().filter(|v| v.call_name().is_some()).count() < 10);
        let root = resolve(&parse(&format!("o = {{\"{}\": 1}}\nroot = Stack([{}])", "k".repeat(195_000), vec!["o"; 1_666].join(", "))));
        assert!(root.prop("children").list().iter().filter(|v| matches!(v, V::Obj(_))).count() < 10);
    }

    #[test]
    fn huge_numbers_are_not_numbers() {
        assert_eq!(js_num(f64::INFINITY), "Infinity");
        assert_eq!(V::Num(f64::INFINITY).num(), None);
        assert_eq!(resolve(&parse("root = Progress(\"x\", 1e999)")).prop("value").num(), None);
    }

    #[test]
    fn charts_refuse_what_the_plot_cannot_draw() {
        let p = |t: &str| resolve(&parse(t));
        let c = p("root = LineChart([], [Series(\"a\", [])])");
        assert!(chart(ChartType::Line, c.prop("labels"), c.prop("series")).is_none());
        let c = p("root = LineChart([\"a\", \"b\"], [Series(\"x\", [null, \"n\"])])");
        assert!(chart(ChartType::Line, c.prop("labels"), c.prop("series")).is_none());
        // Short and long series are padded and cut to the labels; empty ones dropped; at most 5.
        let c = p("root = BarChart([\"a\", \"b\", \"c\"], [Series(\"x\", [1]), Series(\"y\", [1, 2, 3, 4]), Series(\"z\", []), Series(\"\", [\"7\"])])");
        let spec = chart(ChartType::Bar, c.prop("labels"), c.prop("series")).unwrap();
        assert_eq!(spec.series, ["x", "y", "Series"]);
        assert_eq!(spec.values, vec![vec![Some(1.0), Some(1.0), Some(7.0)], vec![None, Some(2.0), None], vec![None, Some(3.0), None]]);
        let many = (0..9).map(|i| format!("Series(\"s{i}\", [1])")).collect::<Vec<_>>().join(", ");
        let c = p(&format!("root = BarChart([\"a\"], [{many}])"));
        assert_eq!(chart(ChartType::Bar, c.prop("labels"), c.prop("series")).unwrap().series.len(), 5);
    }

    #[test]
    fn is_the_library_the_backend_teaches_the_model() {
        let rust = include_str!("../../zwork-backend/src/widgets.rs");
        for (name, props) in WIDGET_LIBRARY {
            let found = rust.match_indices(&format!("{name}(")).any(|(at, _)| {
                let after = &rust[at + name.len() + 1..];
                let Some(end) = after.find(')') else { return false };
                let got: Vec<&str> = after[..end].split(", ").map(|a| a.trim_end_matches('?')).filter(|a| !a.is_empty()).collect();
                got == *props
            });
            assert!(found, "{name} is not taught as {name}({})", props.join(", "));
        }
    }
}
