//! Finance: markets, a stock page, a screener, the earnings calendar, what you
//! own, practice trading and price alerts. Mirrors the React `FinancePage`
//! (everything goes through `/api/finance*`).
//!
//! Like React, Finance isn't behind a flag: it shows in the sidebar once the
//! person has a Finance chat, or when they turn it on in Settings.
//!
//! State lives here, like Mail and Meetings: the page refreshes quotes every
//! minute while it is open and stops when it closes.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use super::*;
use crate::ui::page::{act, ask_button, quoted, Confirm};
use crate::ui_blocks::{ChartSpec, ChartType};

/// The strip at the top of Markets (React `INDEX_STRIP`).
const INDEX_STRIP: &[(&str, &str)] =
    &[("^GSPC", "S&P 500"), ("^IXIC", "Nasdaq"), ("^DJI", "Dow"), ("^RUT", "Russell 2000"), ("CL=F", "Oil"), ("GC=F", "Gold")];
const RANGES: &[(&str, &str)] = &[("1d", "1D"), ("5d", "5D"), ("1mo", "1M"), ("6mo", "6M"), ("ytd", "YTD"), ("1y", "1Y"), ("5y", "5Y")];
/// Quotes refresh this often while the page is open (in 500ms ticks).
const QUOTE_TICKS: u32 = 120;
const DISCLAIMER: &str = "zWork isn't a financial advisor. Prices are delayed and may be wrong; check with your broker before you trade.";

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

pub(crate) fn finance_visible(root: &Root) -> bool {
    root.view == View::Finance
        || root.prefs.show_finance.unwrap_or_else(|| root.chat_summaries.iter().any(|c| c.crew_id == "finance"))
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|f| f.is_finite())
}

/// Indexes and futures have no company behind them (no watch, no filings).
pub(crate) fn is_index(sym: &str) -> bool {
    sym.starts_with('^') || sym.contains('=')
}

fn group_digits(int: &str) -> String {
    let n = int.len();
    let mut out = String::with_capacity(n + n / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (n - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1,234.50" with a true minus sign.
pub(crate) fn fmt_fixed(v: f64, dp: usize) -> String {
    let s = format!("{:.dp$}", v.abs());
    let (int, frac) = s.split_once('.').map_or((s.as_str(), ""), |(a, b)| (a, b));
    let neg = v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
    format!("{}{}{}{}", if neg { "−" } else { "" }, group_digits(int), if frac.is_empty() { "" } else { "." }, frac)
}

pub(crate) fn fmt_price(v: Option<f64>) -> String {
    v.map_or("–".into(), |v| fmt_fixed(v, 2))
}

/// Whole cents, so totals add up exactly.
pub(crate) fn cents(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

/// "$1,234.56", "−$5.00"; `signed` adds "+" to gains.
pub(crate) fn fmt_cents(c: i64, signed: bool) -> String {
    let a = c.unsigned_abs();
    let sign = if c < 0 { "−" } else if signed && c > 0 { "+" } else { "" };
    format!("{sign}${}.{:02}", group_digits(&(a / 100).to_string()), a % 100)
}

pub(crate) fn fmt_usd(v: Option<f64>) -> String {
    v.map_or("–".into(), |v| fmt_cents(cents(v), false))
}

/// "$2.35T", "−1.20B", "512"; `prefix` goes after the sign.
pub(crate) fn fmt_big(v: Option<f64>, prefix: &str) -> String {
    let Some(v) = v else { return "–".into() };
    let a = v.abs();
    let sign = if v < 0.0 { "−" } else { "" };
    let (n, suf) = match a {
        a if a >= 1e12 => (a / 1e12, "T"),
        a if a >= 1e9 => (a / 1e9, "B"),
        a if a >= 1e6 => (a / 1e6, "M"),
        a if a >= 1e3 => (a / 1e3, "K"),
        a => return format!("{sign}{prefix}{}", fmt_fixed(a, 0)),
    };
    format!("{sign}{prefix}{n:.2}{suf}")
}

pub(crate) fn fmt_pct(v: Option<f64>, signed: bool) -> String {
    match v {
        None => "–".into(),
        Some(v) if signed && v > 0.0 => format!("+{}%", fmt_fixed(v, 2)),
        Some(v) => format!("{}%", fmt_fixed(v, 2)),
    }
}

/// Shares can be fractional: up to 4 decimals, trailing zeros dropped.
pub(crate) fn fmt_shares(v: f64) -> String {
    let s = fmt_fixed(v, 4);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A positive number typed by a person ("1,200", "$12.50").
pub(crate) fn parse_amount(s: &str) -> Option<f64> {
    let t: String = s.chars().filter(|c| !matches!(c, ',' | '$' | ' ')).collect();
    t.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Totals {
    pub value: i64,
    pub day: i64,
    /// Only when every holding has an average cost.
    pub cost: Option<i64>,
}

/// Value, today's change and cost of holdings `[{symbol, shares, cost}]`, in cents.
pub(crate) fn totals(holdings: &[Value], quotes: &HashMap<String, Value>) -> Totals {
    let mut t = Totals { value: 0, day: 0, cost: Some(0) };
    for h in holdings {
        let shares = num(h, "shares").unwrap_or(0.0);
        let q = quotes.get(&s(h, "symbol"));
        t.value += cents(q.and_then(|q| num(q, "price")).unwrap_or(0.0) * shares);
        t.day += cents(q.and_then(|q| num(q, "change")).unwrap_or(0.0) * shares);
        t.cost = t.cost.zip(num(h, "cost")).map(|(c, cost)| c + cents(cost * shares));
    }
    t
}

/// Every holding has a price, so its totals mean something.
pub(crate) fn all_priced(holdings: &[Value], quotes: &HashMap<String, Value>) -> bool {
    holdings.iter().all(|h| quotes.get(&s(h, "symbol")).is_some_and(|q| num(q, "price").is_some()))
}

/// "Tue, Dec 22" from "2026-12-22" (left as it is when it isn't a date).
pub(crate) fn short_date(d: &str) -> String {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_or_else(|_| d.to_string(), |x| x.format("%a, %b %-d").to_string())
}

/// Biggest gainers or losers, top 8, one row per company (share classes merged).
pub(crate) fn movers(rows: &[Value], up: bool) -> Vec<Value> {
    let mut v: Vec<&Value> =
        rows.iter().filter(|r| num(r, "changePct").is_some_and(|c| if up { c > 0.0 } else { c < 0.0 })).collect();
    v.sort_by(|a, b| {
        let (x, y) = (num(a, "changePct").unwrap_or(0.0), num(b, "changePct").unwrap_or(0.0));
        if up { y.total_cmp(&x) } else { x.total_cmp(&y) }
    });
    let mut seen = HashSet::new();
    v.into_iter()
        .filter(|r| {
            let name = s(r, "name");
            let base = name.find(" (Class ").map_or(name.as_str(), |i| &name[..i]).to_string();
            seen.insert(base)
        })
        .take(8)
        .cloned()
        .collect()
}

/// The quotes endpoint takes up to 20 symbols per request.
pub(crate) fn quote_batches(syms: &[String]) -> Vec<String> {
    syms.chunks(20).map(|c| c.join(",")).collect()
}

pub(crate) fn form_description(form: &str) -> &'static str {
    match form.trim_end_matches("/A") {
        "10-K" => "Annual report",
        "10-Q" => "Quarterly report",
        "8-K" => "Company announcement",
        "20-F" | "40-F" => "Annual report (foreign company)",
        "6-K" => "Report (foreign company)",
        "DEF 14A" => "Proxy statement",
        "4" => "Insider trade",
        "S-1" | "S-3" => "Registration",
        "424B2" => "Prospectus",
        "SC 13G" => "Big shareholder stake",
        "SC 13D" => "Activist stake",
        _ => "Filing",
    }
}

fn enc(s: &str) -> String {
    crate::api::urlencode(s)
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Markets,
    Screener,
    Calendar,
    Portfolio,
    Stock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StockTab {
    Overview,
    Financials,
    Earnings,
    Filings,
    Ownership,
    News,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Cap,
    Today,
    Ytd,
    Pe,
}

struct State {
    tab: Tab,
    stock_tab: StockTab,
    symbol: Option<String>,
    range: &'static str,
    quarterly: bool,
    sort: Sort,
    /// The page is too narrow for every table column.
    narrow: bool,
    practice: bool,
    buy: bool,
    limit_order: bool,
    alert_above: bool,
    /// GET responses by path (or a plain error).
    cache: HashMap<String, Result<Value, String>>,
    pending: HashSet<String>,
    quotes: HashMap<String, Value>,
    asked: HashSet<String>,
    search_q: String,
    busy: bool,
    error: Option<String>,
    notice: Option<String>,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        tab: Tab::Markets,
        stock_tab: StockTab::Overview,
        symbol: None,
        range: "1d",
        quarterly: false,
        sort: Sort::Cap,
        narrow: false,
        practice: false,
        buy: true,
        limit_order: false,
        alert_above: true,
        cache: HashMap::new(),
        pending: HashSet::new(),
        quotes: HashMap::new(),
        asked: HashSet::new(),
        search_q: String::new(),
        busy: false,
        error: None,
        notice: None,
        dirty: false,
    })
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut g);
    g.dirty = true;
    r
}

fn read<R>(f: impl FnOnce(&State) -> R) -> R {
    f(&STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

thread_local! {
    /// Text fields, made the first time they're shown.
    static FIELDS: RefCell<HashMap<&'static str, Entity<InputState>>> = RefCell::new(HashMap::new());
    static LABELS: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new());
}

fn field(key: &'static str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Root>) -> Entity<InputState> {
    if let Some(e) = FIELDS.with(|f| f.borrow().get(key).cloned()) {
        return e;
    }
    let e = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    cx.observe(&e, |_this, _e, cx| cx.notify()).detach();
    FIELDS.with(|f| f.borrow_mut().insert(key, e.clone()));
    e
}

fn field_text(key: &'static str, cx: &App) -> String {
    FIELDS.with(|f| f.borrow().get(key).map(|e| e.read(cx).value().trim().to_string())).unwrap_or_default()
}

fn clear_fields(keys: &[&'static str], window: &mut Window, cx: &mut Context<Root>) {
    for k in keys {
        if let Some(e) = FIELDS.with(|f| f.borrow().get(k).cloned()) {
            e.update(cx, |st, cx| st.set_value("", window, cx));
        }
    }
}

fn load(api: crate::api::Api, path: String) {
    with(|s| s.pending.insert(path.clone()));
    runtime().spawn(async move {
        let r = api.get(&path).await.map_err(|e| api_error_text(&e));
        with(|s| {
            s.pending.remove(&path);
            s.cache.insert(path, r);
        });
    });
}

/// The cached response for `path`, starting a fetch the first time.
fn cached(api: &crate::api::Api, path: &str) -> Option<Result<Value, String>> {
    let (hit, pending) = read(|s| (s.cache.get(path).cloned(), s.pending.contains(path)));
    if hit.is_none() && !pending {
        load(api.clone(), path.to_string());
    }
    hit
}

fn cached_ok(path: &str) -> Option<Value> {
    read(|s| s.cache.get(path).and_then(|r| r.as_ref().ok().cloned()))
}

fn fetch_quotes(api: crate::api::Api, syms: Vec<String>) {
    if syms.is_empty() {
        return;
    }
    with(|s| s.asked.extend(syms.iter().cloned()));
    runtime().spawn(async move {
        for batch in quote_batches(&syms) {
            let Ok(v) = api.get(&format!("/api/finance/quotes?symbols={}", enc(&batch))).await else { continue };
            let list = v.as_array().cloned().unwrap_or_default();
            with(|s| {
                for q in list {
                    let sym = crate::model::s(&q, "symbol");
                    if !sym.is_empty() {
                        s.quotes.insert(sym, q);
                    }
                }
            });
        }
    });
}

/// Everything on the page that shows a live price.
fn wanted_symbols() -> Vec<String> {
    let mut out: Vec<String> = INDEX_STRIP.iter().map(|(s, _)| s.to_string()).collect();
    let mut add = |v: Option<Value>, list: &str, sym_key: Option<&str>| {
        for x in v.as_ref().and_then(|v| v.get(list)).and_then(Value::as_array).into_iter().flatten() {
            let sym = match sym_key {
                Some(k) => crate::model::s(x, k),
                None => x.as_str().unwrap_or_default().to_string(),
            };
            if !sym.is_empty() && !out.contains(&sym) {
                out.push(sym);
            }
        }
    };
    add(cached_ok("/api/finance/watchlist"), "watchlist", None);
    add(cached_ok("/api/finance/portfolio"), "holdings", Some("symbol"));
    add(cached_ok("/api/finance/practice"), "positions", Some("symbol"));
    if let Some(sym) = read(|s| s.symbol.clone()) {
        if !out.contains(&sym) {
            out.push(sym);
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Method {
    Post,
    Put,
    Delete,
}

/// A change: the response replaces the cached GET at `key`; `done` words the
/// result (Err shows as an error).
fn send(api: crate::api::Api, m: Method, path: String, body: Value, key: &'static str, done: fn(&Value) -> Result<Option<String>, String>) {
    with(|s| {
        s.busy = true;
        s.error = None;
        s.notice = None;
    });
    runtime().spawn(async move {
        let r = match m {
            Method::Post => api.post(&path, body).await,
            Method::Put => api.put(&path, body).await,
            Method::Delete => api.delete(&path).await,
        };
        with(|s| {
            s.busy = false;
            match r {
                Ok(v) => {
                    match done(&v) {
                        Ok(n) => s.notice = n,
                        Err(e) => s.error = Some(e),
                    }
                    s.cache.insert(key.to_string(), Ok(v));
                    // New symbols get a price on the next tick.
                    s.asked.clear();
                }
                Err(e) => s.error = Some(api_error_text(&e)),
            }
        });
    });
}

fn no_note(_: &Value) -> Result<Option<String>, String> {
    Ok(None)
}

fn order_note(v: &Value) -> Result<Option<String>, String> {
    let Some(o) = v.get("orders").and_then(Value::as_array).and_then(|a| a.first()) else { return Ok(None) };
    let (sym, shares) = (s(o, "symbol"), fmt_shares(num(o, "shares").unwrap_or(0.0)));
    let side = if s(o, "side") == "sell" { "Sell" } else { "Buy" };
    match s(o, "status").as_str() {
        "filled" => Ok(Some(format!("Practice order filled: {side} {shares} {sym} at {}.", fmt_usd(num(o, "price"))))),
        "open" => Ok(Some(format!(
            "Limit order placed. It fills when {sym} reaches {} (checked every 15 minutes).",
            fmt_usd(num(o, "limit"))
        ))),
        _ => Err(o.get("note").and_then(Value::as_str).unwrap_or("The practice order didn't go through.").to_string()),
    }
}

impl Root {
    pub(crate) fn finance_open(&mut self, cx: &mut Context<Self>) {
        for p in ["/api/finance/watchlist", "/api/finance/portfolio", "/api/finance/practice"] {
            cached(&self.api, p);
        }
        with(|s| s.asked.clear());
        self.finance_watch(cx);
    }

    fn finance_watch(&mut self, cx: &mut Context<Self>) {
        if self.finance_poll.is_some() {
            return;
        }
        self.finance_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this
                    .update(cx, |root, cx| {
                        if root.view != View::Finance {
                            root.finance_poll = None;
                            return false;
                        }
                        if tick.is_multiple_of(QUOTE_TICKS) {
                            with(|s| {
                                s.asked.clear();
                                // Retry anything that failed (offline, a slow source).
                                s.cache.retain(|_, r| r.is_ok());
                                // A half-built market list fills in over time.
                                if s.cache.get("/api/finance/universe").is_some_and(|r| {
                                    r.as_ref().is_ok_and(|v| v.get("complete").and_then(Value::as_bool) == Some(false))
                                }) {
                                    s.cache.remove("/api/finance/universe");
                                }
                            });
                        }
                        let asked = read(|s| s.asked.clone());
                        let missing: Vec<String> = wanted_symbols().into_iter().filter(|x| !asked.contains(x)).collect();
                        fetch_quotes(root.api.clone(), missing);
                        let dirty = std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty);
                        if dirty {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn finance_open_symbol(&mut self, sym: String, window: &mut Window, cx: &mut Context<Self>) {
        with(|s| {
            s.symbol = Some(sym);
            s.tab = Tab::Stock;
            s.stock_tab = StockTab::Overview;
            s.search_q.clear();
        });
        clear_fields(&["search"], window, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    pub(crate) fn render_finance(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let search = field("search", "Search a company or ticker", window, cx);
        let q = search.read(cx).value().trim().to_string();
        let narrow = f32::from(window.viewport_size().width) - if self.sidebar_open { 258.0 } else { 10.0 } < 850.0;
        with(|s| s.narrow = narrow);
        if read(|s| s.search_q != q) {
            with(|s| s.search_q = q.clone());
        }
        let (tab, symbol, error, notice) = read(|s| (s.tab, s.symbol.clone(), s.error.clone(), s.notice.clone()));

        let mut tabs: Vec<(Tab, &'static str, Option<usize>)> =
            vec![(Tab::Markets, "Markets", None), (Tab::Screener, "Screener", None), (Tab::Calendar, "Calendar", None), (Tab::Portfolio, "Portfolio", None)];
        let sym_label: &'static str = match &symbol {
            // shortcut: keeps one short string per symbol opened this session (the tab needs a 'static label); fine for browsing, revisit if segmented takes owned labels.
            Some(sym) => LABELS.with(|l| *l.borrow_mut().entry(sym.clone()).or_insert_with(|| Box::leak(sym.clone().into_boxed_str()))),
            None => "",
        };
        if symbol.is_some() {
            tabs.push((Tab::Stock, sym_label, None));
        }
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .child(segmented("fin_tab", &tabs, &tab, &p, cx, |_this, v, _w, cx| {
                with(|s| s.tab = v);
                cx.notify();
            }))
            .child(div().w(px(260.)).child(widgets::input_box(&p, &search)))
            .into_any_element();

        let mut col = div().flex().flex_col().gap(px(16.)).w_full();
        if !q.is_empty() {
            col = col.child(self.finance_search_results(&q, cx));
        }
        if let Some(e) = error {
            col = col.child(banner(&p, &e, true, cx));
        } else if let Some(n) = notice {
            col = col.child(banner(&p, &n, false, cx));
        }
        col = col.child(match tab {
            Tab::Markets => self.finance_markets(cx),
            Tab::Screener => self.finance_screener(cx),
            Tab::Calendar => self.finance_calendar(cx),
            Tab::Portfolio => self.finance_portfolio(window, cx),
            Tab::Stock => match symbol {
                Some(sym) => self.finance_stock(&sym, cx),
                None => self.finance_markets(cx),
            },
        });
        col = col.child(div().pt(px(8.)).text_size(px(11.5)).line_height(px(17.)).text_color(p.ink_muted).child(DISCLAIMER));
        self.page_shell_full(
            "finance_scroll",
            "Finance",
            "New York trading hours. Prices are delayed about 15 minutes.",
            None,
            Some(toolbar),
            col.into_any_element(),
            window,
            cx,
        )
    }

    fn finance_search_results(&self, q: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let body = match cached(&self.api, &format!("/api/finance/search?q={}", enc(q))) {
            None => muted(&p, "Searching…"),
            Some(Err(e)) => muted(&p, &e),
            Some(Ok(v)) => {
                let list = v.as_array().cloned().unwrap_or_default();
                if list.is_empty() {
                    muted(&p, "Nothing matches that name or ticker.")
                } else {
                    let mut c = card(&p);
                    for (i, r) in list.iter().take(8).enumerate() {
                        let sym = s(r, "symbol");
                        let sym2 = sym.clone();
                        c = c.child(
                            click_row(format!("fin_sr_{i}"), i > 0, &p, cx, move |this, w, cx| this.finance_open_symbol(sym2.clone(), w, cx))
                                .child(cell(sym, 90., false, p.ink).font_weight(FontWeight::MEDIUM))
                                .child(grow(s(r, "name"), p.ink_soft))
                                .child(cell(s(r, "exchange"), 120., true, p.ink_muted)),
                        );
                    }
                    c.into_any_element()
                }
            }
        };
        body
    }

    // ---- Markets ----------------------------------------------------------

    fn finance_markets(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let quotes = read(|s| s.quotes.clone());
        let mut strip = div().flex().flex_row().flex_wrap().gap(px(8.)).w_full();
        for (i, (sym, name)) in INDEX_STRIP.iter().enumerate() {
            let q = quotes.get(*sym);
            let sym2 = sym.to_string();
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("fin_idx_{i}")))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(130.))
                    .flex_1()
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_raised)
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.paper_raised.blend(p.overlay_hover)))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, w, cx| this.finance_open_symbol(sym2.clone(), w, cx)))
                    .child(div().text_size(px(12.)).text_color(p.ink_muted).child(*name))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(fmt_price(q.and_then(|q| num(q, "price")))))
                    .child(change_el(&p, q.and_then(|q| num(q, "changePct")), true)),
            );
        }

        // Watchlist
        let watch: Vec<String> = cached(&self.api, "/api/finance/watchlist")
            .and_then(|r| r.ok())
            .and_then(|v| v.get("watchlist").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect();
        let watch_el = if watch.is_empty() {
            muted(&p, "Search for a company and press Watch to keep it here.")
        } else {
            let mut c = card(&p);
            for (i, sym) in watch.iter().enumerate() {
                let q = quotes.get(sym);
                let (sym2, sym3, list) = (sym.clone(), sym.clone(), watch.clone());
                c = c.child(
                    click_row(format!("fin_w_{i}"), i > 0, &p, cx, move |this, w, cx| this.finance_open_symbol(sym2.clone(), w, cx))
                        .child(cell(sym.clone(), 90., false, p.ink).font_weight(FontWeight::MEDIUM))
                        .child(grow(q.map(|q| s(q, "name")).unwrap_or_default(), p.ink_soft))
                        .child(cell(fmt_price(q.and_then(|q| num(q, "price"))), 100., true, p.ink))
                        .child(div().w(px(90.)).flex().justify_end().child(change_el(&p, q.and_then(|q| num(q, "changePct")), true)))
                        .child(row_icon_btn(format!("fin_unwatch_{i}"), IconName::X, &p, cx, move |this, _w, cx| {
                            let rest: Vec<&String> = list.iter().filter(|x| **x != sym3).collect();
                            send(this.api.clone(), Method::Put, "/api/finance/watchlist".into(), json!({ "watchlist": rest }), "/api/finance/watchlist", no_note);
                            cx.notify();
                        })),
                );
            }
            c.into_any_element()
        };

        // Biggest moves
        let moves_el = match cached(&self.api, "/api/finance/universe") {
            None => muted(&p, "Loading the market…"),
            Some(Err(e)) => muted(&p, &e),
            Some(Ok(u)) => {
                let rows = u.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
                let list = |title: &str, items: Vec<Value>, key: &str, cx: &mut Context<Self>| {
                    let mut c = card(&p).flex_1().min_w(px(260.));
                    c = c.child(div().px(px(16.)).pt(px(12.)).pb(px(4.)).text_size(px(12.)).text_color(p.ink_muted).child(title.to_string()));
                    for (i, r) in items.iter().enumerate() {
                        let sym = s(r, "symbol");
                        let sym2 = sym.clone();
                        c = c.child(
                            click_row(format!("fin_{key}_{i}"), true, &p, cx, move |this, w, cx| this.finance_open_symbol(sym2.clone(), w, cx))
                                .child(cell(sym, 70., false, p.ink).font_weight(FontWeight::MEDIUM))
                                .child(grow(s(r, "name"), p.ink_soft))
                                .child(div().w(px(80.)).flex().justify_end().child(change_el(&p, num(r, "changePct"), true))),
                        );
                    }
                    c
                };
                let up = list("Gainers", movers(&rows, true), "up", cx);
                let down = list("Losers", movers(&rows, false), "down", cx);
                div().flex().flex_row().flex_wrap().gap(px(12.)).w_full().child(up).child(down).into_any_element()
            }
        };

        // Coming up today
        let soon_el = match cached(&self.api, "/api/finance/calendar?range=1") {
            None => muted(&p, "Loading…"),
            Some(Err(e)) => muted(&p, &e),
            Some(Ok(v)) => {
                let mut e = v.get("earnings").and_then(Value::as_array).cloned().unwrap_or_default();
                e.sort_by(|a, b| num(b, "marketCap").unwrap_or(0.0).total_cmp(&num(a, "marketCap").unwrap_or(0.0)));
                if e.is_empty() {
                    muted(&p, "No big earnings reports today.")
                } else {
                    self.earnings_rows(&e[..e.len().min(6)], "soon", cx)
                }
            }
        };

        let news_el = self.news_list("/api/finance/news?q=stock%20market&symbol=", "mnews", cx);

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(strip)
            .child(section_heading(&p, "Watchlist", Some(watch.len()), None))
            .child(watch_el)
            .child(section_heading(&p, "Biggest moves", None, Some("Today, across large US companies.")))
            .child(moves_el)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .child(section_heading(&p, "Coming up", None, Some("Earnings reports today.")))
                    .child(vbtn("fin_full_cal", None, "Full calendar", VBtn::Ghost, false, &p, cx, |_this, _w, cx| {
                        with(|s| s.tab = Tab::Calendar);
                        cx.notify();
                    })),
            )
            .child(soon_el)
            .child(section_heading(&p, "News", None, None))
            .child(news_el)
            .into_any_element()
    }

    fn earnings_rows(&self, rows: &[Value], key: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let narrow = read(|s| s.narrow);
        let mut c = card(&p);
        for (i, r) in rows.iter().enumerate() {
            let sym = s(r, "symbol");
            let sym2 = sym.clone();
            let time = match s(r, "time").as_str() {
                t if t.contains("pre") => "Before the open".to_string(),
                t if t.contains("after") => "After the close".to_string(),
                _ => String::new(),
            };
            c = c.child(
                click_row(format!("fin_{key}_{i}"), i > 0, &p, cx, move |this, w, cx| this.finance_open_symbol(sym2.clone(), w, cx))
                    .child(cell(short_date(&s(r, "date")), 90., false, p.ink_muted))
                    .child(cell(sym, 70., false, p.ink).font_weight(FontWeight::MEDIUM))
                    .child(grow(s(r, "name"), p.ink_soft))
                    .child(cell(time, 120., true, p.ink_muted))
                    .children((!narrow).then(|| cell(format!("Est. {}", fmt_price(num(r, "estimate"))), 100., true, p.ink_muted)))
                    .child(cell(fmt_big(num(r, "marketCap"), "$"), 80., true, p.ink_muted)),
            );
        }
        c.into_any_element()
    }

    fn news_list(&self, path: &str, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        match cached(&self.api, path) {
            None => muted(&p, "Loading headlines…"),
            Some(Err(e)) => muted(&p, &e),
            Some(Ok(v)) => {
                let list = v.as_array().cloned().unwrap_or_default();
                if list.is_empty() {
                    return muted(&p, "No recent headlines.");
                }
                let mut c = card(&p);
                for (i, n) in list.iter().take(10).enumerate() {
                    let url = s(n, "url");
                    let meta = [s(n, "source"), rel_time(n.get("published").and_then(Value::as_i64).unwrap_or(0))]
                        .into_iter()
                        .filter(|x| !x.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    c = c.child(
                        click_row(format!("fin_{key}_{i}"), i > 0, &p, cx, move |_this, _w, _cx| {
                            let _ = crate::open::open_url(&url);
                        })
                        .child(grow(s(n, "title"), p.ink))
                        .child(div().flex_none().text_size(px(12.5)).text_color(p.ink_muted).whitespace_nowrap().child(meta)),
                    );
                }
                c.into_any_element()
            }
        }
    }

    // ---- Screener ---------------------------------------------------------

    fn finance_screener(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let sort = read(|s| s.sort);
        let u = match cached(&self.api, "/api/finance/universe") {
            None => return muted(&p, "Loading the market…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(u)) => u,
        };
        let mut rows = u.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        let key = match sort {
            Sort::Cap => "marketCap",
            Sort::Today => "changePct",
            Sort::Ytd => "changeYtd",
            Sort::Pe => "pe",
        };
        // P/E: cheapest first, blanks and losses last; the rest biggest first.
        rows.retain(|r| sort != Sort::Pe || num(r, key).is_some_and(|v| v > 0.0));
        rows.sort_by(|a, b| {
            let (x, y) = (num(a, key).unwrap_or(f64::MIN), num(b, key).unwrap_or(f64::MIN));
            if sort == Sort::Pe { x.total_cmp(&y) } else { y.total_cmp(&x) }
        });
        let picker = segmented(
            "fin_sort",
            &[(Sort::Cap, "Biggest", None), (Sort::Today, "Today", None), (Sort::Ytd, "This year", None), (Sort::Pe, "Cheapest P/E", None)],
            &sort,
            &p,
            cx,
            |_this, v, _w, cx| {
                with(|s| s.sort = v);
                cx.notify();
            },
        );
        // Keep company names readable: the year column goes first, unless the list is sorted by it.
        let narrow = read(|s| s.narrow) && sort != Sort::Ytd;
        let mut c = card(&p).child(
            header_row(&p)
                .child(cell("Company", 70., false, p.ink_muted))
                .child(grow(String::new(), p.ink_muted))
                .child(cell("Price", 90., true, p.ink_muted))
                .child(cell("Today", 80., true, p.ink_muted))
                .children((!narrow).then(|| cell("This year", 80., true, p.ink_muted)))
                .child(cell("Value", 80., true, p.ink_muted))
                .child(cell("P/E", 60., true, p.ink_muted)),
        );
        // shortcut: shows the first 100 rows, enough to browse by a sort; add paging if people ask for the long tail.
        for (i, r) in rows.iter().take(100).enumerate() {
            let sym = s(r, "symbol");
            let sym2 = sym.clone();
            c = c.child(
                click_row(format!("fin_scr_{i}"), true, &p, cx, move |this, w, cx| this.finance_open_symbol(sym2.clone(), w, cx))
                    .child(cell(sym, 70., false, p.ink).font_weight(FontWeight::MEDIUM))
                    .child(grow(s(r, "name"), p.ink_soft))
                    .child(cell(fmt_price(num(r, "price")), 90., true, p.ink))
                    .child(div().w(px(80.)).flex().justify_end().child(change_el(&p, num(r, "changePct"), true)))
                    .children((!narrow).then(|| div().w(px(80.)).flex().justify_end().child(change_el(&p, num(r, "changeYtd"), true))))
                    .child(cell(fmt_big(num(r, "marketCap"), "$"), 80., true, p.ink_muted))
                    .child(cell(num(r, "pe").map_or("–".into(), |v| fmt_fixed(v, 1)), 60., true, p.ink_muted)),
            );
        }
        let mut col = div().flex().flex_col().gap(px(12.)).w_full().child(div().flex().child(picker));
        if u.get("complete").and_then(Value::as_bool) == Some(false) {
            col = col.child(muted(&p, "Still gathering the full market list. More companies appear in a minute."));
        }
        col.child(c).into_any_element()
    }

    // ---- Calendar ---------------------------------------------------------

    fn finance_calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, "/api/finance/calendar?range=5") {
            None => return muted(&p, "Loading the week…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(v)) => v,
        };
        let mut earnings = v.get("earnings").and_then(Value::as_array).cloned().unwrap_or_default();
        earnings.sort_by(|a, b| {
            s(a, "date").cmp(&s(b, "date")).then(num(b, "marketCap").unwrap_or(0.0).total_cmp(&num(a, "marketCap").unwrap_or(0.0)))
        });
        let economy = v.get("economy").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut eco = card(&p);
        for (i, e) in economy.iter().take(40).enumerate() {
            eco = eco.child(
                plain_row(&p, i > 0)
                    .child(cell(short_date(&s(e, "date")), 90., false, p.ink_muted))
                    .child(cell(s(e, "time"), 70., false, p.ink_muted))
                    .child(grow(s(e, "event"), p.ink))
                    .child(cell(format!("Actual {}", str_or_dash(e, "actual")), 110., true, p.ink_soft))
                    .child(cell(format!("Expected {}", str_or_dash(e, "consensus")), 120., true, p.ink_muted)),
            );
        }
        // shortcut: the 60 biggest reports of the week; add a day filter if people want the small ones.
        earnings.truncate(60);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(section_heading(&p, "Earnings this week", Some(earnings.len()), Some("Biggest companies first on each day.")))
            .child(if earnings.is_empty() { muted(&p, "No earnings reports this week.") } else { self.earnings_rows(&earnings, "cal", cx) })
            .child(section_heading(&p, "Economy", Some(economy.len()), Some("US releases that can move markets.")))
            .child(if economy.is_empty() { muted(&p, "No releases this week.") } else { eco.into_any_element() })
            .into_any_element()
    }

    // ---- Stock ------------------------------------------------------------

    fn finance_stock(&self, sym: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (range, stock_tab, quote) = read(|s| (s.range, s.stock_tab, s.quotes.get(sym).cloned()));
        let es = enc(sym);
        let chart = cached(&self.api, &format!("/api/finance/chart?symbol={es}&range={range}"));
        let q = quote.or_else(|| chart.as_ref().and_then(|c| c.as_ref().ok().cloned())).unwrap_or(Value::Null);
        let company = !is_index(sym);

        let watch: Vec<String> = cached_ok("/api/finance/watchlist")
            .and_then(|v| v.get("watchlist").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect();
        let watching = watch.iter().any(|x| x == sym);
        let sym_owned = sym.to_string();
        let watch_btn = company.then(|| {
            vbtn(
                "fin_watch",
                Some(if watching { IconName::Check } else { IconName::Plus }),
                if watching { "Watching" } else { "Watch" },
                if watching { VBtn::Secondary } else { VBtn::Primary },
                !watching && watch.len() >= 20,
                &p,
                cx,
                move |this, _w, cx| {
                    let mut list: Vec<String> = watch.iter().filter(|x| **x != sym_owned).cloned().collect();
                    if !watching {
                        list.push(sym_owned.clone());
                    }
                    send(this.api.clone(), Method::Put, "/api/finance/watchlist".into(), json!({ "watchlist": list }), "/api/finance/watchlist", no_note);
                    cx.notify();
                },
            )
        });
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.)).text_color(p.ink_muted).child(format!("{} · {}", sym, s(&q, "name"))))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap(px(10.))
                            .child(div().text_size(px(26.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(fmt_price(num(&q, "price"))))
                            .child(change_el(&p, num(&q, "changePct"), true)),
                    ),
            )
            .children(watch_btn);

        let range_picker = segmented(
            "fin_range",
            &RANGES.iter().map(|(v, l)| (*v, *l, None)).collect::<Vec<_>>(),
            &range,
            &p,
            cx,
            |_this, v, _w, cx| {
                with(|s| s.range = v);
                cx.notify();
            },
        );
        let chart_el = match &chart {
            None => muted(&p, "Loading the chart…"),
            Some(Err(e)) => muted(&p, e),
            Some(Ok(c)) => price_chart(c, sym, range, &p),
        };

        let mut tabs = vec![(StockTab::Overview, "Overview", None), (StockTab::News, "News", None)];
        if company {
            tabs.splice(
                1..1,
                [(StockTab::Financials, "Financials", None), (StockTab::Earnings, "Earnings", None), (StockTab::Filings, "Filings", None), (StockTab::Ownership, "Ownership", None)],
            );
        }
        let tab = if company { stock_tab } else if stock_tab == StockTab::News { StockTab::News } else { StockTab::Overview };
        let tab_picker = segmented("fin_stab", &tabs, &tab, &p, cx, |_this, v, _w, cx| {
            with(|s| s.stock_tab = v);
            cx.notify();
        });
        let body = match tab {
            StockTab::Overview => self.stock_overview(sym, &q, company, cx),
            StockTab::Financials => self.stock_financials(sym, cx),
            StockTab::Earnings => self.stock_earnings(sym),
            StockTab::Filings => self.stock_filings(sym, cx),
            StockTab::Ownership => self.stock_ownership(sym),
            StockTab::News => {
                let name = s(&q, "name");
                self.news_list(&format!("/api/finance/news?q={}&symbol={es}", enc(&name)), "snews", cx)
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(header)
            .child(range_picker)
            .child(chart_el)
            .child(tab_picker)
            .child(body)
            .into_any_element()
    }

    fn stock_overview(&self, sym: &str, q: &Value, company: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let prof = if company { cached(&self.api, &format!("/api/finance/profile?symbol={}", enc(sym))).and_then(|r| r.ok()) } else { None };
        let pr = prof.clone().unwrap_or(Value::Null);
        let range = |lo: &str, hi: &str| format!("{} – {}", fmt_price(num(q, lo)), fmt_price(num(q, hi)));
        let mut stats = vec![
            ("Previous close", fmt_price(num(q, "previousClose"))),
            ("Day range", range("dayLow", "dayHigh")),
            ("52-week range", range("yearLow", "yearHigh")),
            ("Volume", fmt_big(num(q, "volume"), "")),
        ];
        if company {
            stats.extend([
                ("Market cap", fmt_big(num(&pr, "marketCap"), "$")),
                ("Dividend yield", fmt_pct(num(&pr, "yield"), false)),
                ("Sector", str_or_dash(&pr, "sector")),
                ("Ex-dividend", str_or_dash(&pr, "exDividend")),
            ]);
        }
        let mut grid = div().flex().flex_row().flex_wrap().w_full().px(px(16.)).py(px(8.));
        for (k, v) in stats {
            grid = grid.child(
                div()
                    .w(relative(0.5))
                    .flex()
                    .flex_row()
                    .justify_between()
                    .gap(px(12.))
                    .pr(px(16.))
                    .py(px(6.))
                    .text_size(px(12.5))
                    .child(div().text_color(p.ink_muted).child(k))
                    .child(div().text_color(p.ink).child(v)),
            );
        }
        let mut col = div().flex().flex_col().gap(px(12.)).w_full().child(card(&p).child(grid));
        let about = s(&pr, "description");
        if !about.is_empty() {
            col = col.child(section_heading(&p, "About", None, None)).child(
                card(&p).child(div().p(px(16.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_soft).child(about)),
            );
            let site = s(&pr, "website");
            if !site.is_empty() {
                col = col.child(vbtn("fin_site", Some(IconName::ExternalLink), "Company website", VBtn::Ghost, false, &p, cx, move |_t, _w, _cx| {
                    let _ = crate::open::open_url(&site);
                }));
            }
        }
        if let Some(a) = pr.get("analysts").filter(|a| a.is_object()) {
            let line = format!(
                "{} · Target {} (range {} – {}) · {} buy, {} hold, {} sell",
                str_or_dash(a, "rating"),
                fmt_usd(num(a, "target")),
                fmt_usd(num(a, "low")),
                fmt_usd(num(a, "high")),
                num(a, "buy").unwrap_or(0.0),
                num(a, "hold").unwrap_or(0.0),
                num(a, "sell").unwrap_or(0.0)
            );
            col = col.child(section_heading(&p, "Analysts", None, None)).child(card(&p).child(plain_row(&p, false).child(grow(line, p.ink_soft))));
        }
        col.into_any_element()
    }

    fn stock_financials(&self, sym: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let quarterly = read(|s| s.quarterly);
        let picker = segmented("fin_period", &[(false, "Yearly", None), (true, "Quarterly", None)], &quarterly, &p, cx, |_t, v, _w, cx| {
            with(|s| s.quarterly = v);
            cx.notify();
        });
        let path = format!("/api/finance/statements?symbol={}&range={}", enc(sym), if quarterly { "quarterly" } else { "annual" });
        let v = match cached(&self.api, &path) {
            None => return muted(&p, "Loading statements…"),
            Some(Err(_)) => return self.yearly_summary(sym),
            Some(Ok(v)) => v,
        };
        let periods: Vec<String> =
            v.get("periods").and_then(Value::as_array).into_iter().flatten().map(|x| x.as_str().unwrap_or("").to_string()).collect();
        let sections = v.get("sections").and_then(Value::as_array).cloned().unwrap_or_default();
        let row_vals = |label: &str| -> Vec<Option<f64>> {
            sections
                .iter()
                .flat_map(|sec| sec.get("rows").and_then(Value::as_array).cloned().unwrap_or_default())
                .find(|r| s(r, "label") == label)
                .and_then(|r| r.get("values").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .iter()
                .map(|x| x.as_f64().map(|f| f / 1e9))
                .collect()
        };
        let (rev, net) = (row_vals("Revenue"), row_vals("Net income"));
        let spec = ChartSpec {
            kind: ChartType::Bar,
            title: Some("Revenue and profit".into()),
            x: "Period".into(),
            series: vec!["Revenue".into(), "Net income".into()],
            unit: Some("$B".into()),
            labels: periods.clone(),
            values: (0..periods.len()).map(|i| vec![rev.get(i).copied().flatten(), net.get(i).copied().flatten()]).collect(),
        };
        let mut col = div().flex().flex_col().gap(px(12.)).w_full().child(div().flex().child(picker)).child(crate::ui::ui_blocks_view::render_chart(&spec, &p));
        // shortcut: the newest 5 periods fit the 960px column; scroll sideways if people want the full history.
        let n = periods.len().min(5);
        let start = periods.len() - n;
        for sec in &sections {
            let mut c = card(&p).child(
                header_row(&p).child(grow(s(sec, "title"), p.ink)).children(periods[start..].iter().map(|x| cell(x.clone(), 90., true, p.ink_muted))),
            );
            for r in sec.get("rows").and_then(Value::as_array).into_iter().flatten() {
                let vals = r.get("values").and_then(Value::as_array).cloned().unwrap_or_default();
                let kind = s(r, "kind");
                c = c.child(plain_row(&p, true).child(grow(s(r, "label"), p.ink_soft)).children((start..periods.len()).map(|i| {
                    let x = vals.get(i).and_then(Value::as_f64);
                    let t = match kind.as_str() {
                        "eps" => fmt_usd(x),
                        "pct" => fmt_pct(x, false),
                        "shares" => fmt_big(x, ""),
                        _ => fmt_big(x, "$"),
                    };
                    cell(t, 90., true, p.ink)
                })));
            }
            col = col.child(c);
        }
        col.child(muted(&p, "US$ · SEC filings")).into_any_element()
    }

    /// When the full statements can't be read, the short yearly summary often still can.
    fn yearly_summary(&self, sym: &str) -> AnyElement {
        let p = self.palette;
        let none = "Statements come from SEC filings, so they show for US-listed companies, not funds or indexes.";
        let years = match cached(&self.api, &format!("/api/finance/financials?symbol={}", enc(sym))) {
            None => return muted(&p, "Loading statements…"),
            Some(Err(_)) => return muted(&p, none),
            Some(Ok(v)) => v.get("years").and_then(Value::as_array).cloned().unwrap_or_default(),
        };
        if years.is_empty() {
            return muted(&p, none);
        }
        let mut c = card(&p).child(
            header_row(&p)
                .child(grow("Year".into(), p.ink_muted))
                .child(cell("Revenue", 100., true, p.ink_muted))
                .child(cell("Operating income", 120., true, p.ink_muted))
                .child(cell("Net income", 100., true, p.ink_muted))
                .child(cell("EPS", 80., true, p.ink_muted)),
        );
        for y in &years {
            c = c.child(
                plain_row(&p, true)
                    .child(grow(str_or_dash(y, "year"), p.ink))
                    .child(cell(fmt_big(num(y, "revenue"), "$"), 100., true, p.ink))
                    .child(cell(fmt_big(num(y, "operatingIncome"), "$"), 120., true, p.ink))
                    .child(cell(fmt_big(num(y, "netIncome"), "$"), 100., true, p.ink))
                    .child(cell(fmt_usd(num(y, "eps")), 80., true, p.ink)),
            );
        }
        div().flex().flex_col().gap(px(8.)).w_full().child(c).child(muted(&p, "US$ · SEC filings, yearly")).into_any_element()
    }

    fn stock_earnings(&self, sym: &str) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, &format!("/api/finance/earnings?symbol={}", enc(sym))) {
            None => return muted(&p, "Loading earnings…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(v)) => v,
        };
        let quarters = v.get("quarters").and_then(Value::as_array).cloned().unwrap_or_default();
        let next = v.get("next").and_then(Value::as_str).filter(|x| !x.is_empty()).unwrap_or("Not announced").to_string();
        let spec = ChartSpec {
            kind: ChartType::Bar,
            title: Some("Earnings per share".into()),
            x: "Quarter".into(),
            series: vec!["Actual".into(), "Estimate".into()],
            unit: Some("$".into()),
            labels: quarters.iter().rev().map(|q| s(q, "quarter")).collect(),
            values: quarters.iter().rev().map(|q| vec![num(q, "eps"), num(q, "estimate")]).collect(),
        };
        let mut c = card(&p).child(
            header_row(&p)
                .child(grow("Quarter".into(), p.ink_muted))
                .child(cell("Reported", 100., true, p.ink_muted))
                .child(cell("Actual", 80., true, p.ink_muted))
                .child(cell("Estimate", 80., true, p.ink_muted))
                .child(cell("Surprise", 80., true, p.ink_muted)),
        );
        for q in &quarters {
            c = c.child(
                plain_row(&p, true)
                    .child(grow(s(q, "quarter"), p.ink))
                    .child(cell(s(q, "date"), 100., true, p.ink_muted))
                    .child(cell(fmt_usd(num(q, "eps")), 80., true, p.ink))
                    .child(cell(fmt_usd(num(q, "estimate")), 80., true, p.ink_muted))
                    .child(div().w(px(80.)).flex().justify_end().child(change_el(&p, num(q, "surprisePct"), false))),
            );
        }
        let mut col = div().flex().flex_col().gap(px(12.)).w_full();
        if !quarters.is_empty() {
            col = col.child(crate::ui::ui_blocks_view::render_chart(&spec, &p)).child(c);
        } else {
            col = col.child(muted(&p, "No earnings history for this company."));
        }
        col.child(card(&p).child(plain_row(&p, false).child(grow("Next report".into(), p.ink_muted)).child(cell(next, 200., true, p.ink))))
            .into_any_element()
    }

    fn stock_filings(&self, sym: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, &format!("/api/finance/filings?symbol={}", enc(sym))) {
            None => return muted(&p, "Loading filings…"),
            Some(Err(_)) => return muted(&p, "Filings come from the SEC, so they show for US-listed companies."),
            Some(Ok(v)) => v,
        };
        let list = v.as_array().or_else(|| v.get("filings").and_then(Value::as_array)).cloned().unwrap_or_default();
        if list.is_empty() {
            return muted(&p, "No recent filings.");
        }
        let mut c = card(&p);
        for (i, f) in list.iter().take(40).enumerate() {
            let url = s(f, "url");
            let form = s(f, "form");
            c = c.child(
                click_row(format!("fin_fil_{i}"), i > 0, &p, cx, move |_t, _w, _cx| {
                    let _ = crate::open::open_url(&url);
                })
                .child(cell(s(f, "date"), 90., false, p.ink_muted))
                .child(cell(form.clone(), 70., false, p.ink).font_weight(FontWeight::MEDIUM))
                .child(grow(form_description(&form).into(), p.ink_soft))
                .child(widgets::icon(IconName::ExternalLink, p.ink_faint, 13.)),
            );
        }
        c.into_any_element()
    }

    fn stock_ownership(&self, sym: &str) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, &format!("/api/finance/ownership?symbol={}", enc(sym))) {
            None => return muted(&p, "Loading ownership…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(v)) => v,
        };
        let insiders = v.get("insiders").and_then(Value::as_array).cloned().unwrap_or_default();
        let holders = v.get("holders").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut ins = card(&p);
        for (i, t) in insiders.iter().take(20).enumerate() {
            let kind = s(t, "type").to_lowercase();
            let (word, color) = if kind.contains("sale") || kind.contains("sell") || kind.contains("sold") {
                ("Sold", p.error_text())
            } else if kind.contains("buy") || kind.contains("purchase") || kind.contains("bought") {
                ("Bought", p.success_text())
            } else {
                ("Other", p.ink_muted)
            };
            ins = ins.child(
                plain_row(&p, i > 0)
                    .child(cell(s(t, "date"), 90., false, p.ink_muted))
                    .child(grow(format!("{} · {}", s(t, "name"), s(t, "role")), p.ink))
                    .child(cell(word, 60., true, color))
                    .child(cell(fmt_big(num(t, "shares"), ""), 80., true, p.ink_soft))
                    .child(cell(fmt_usd(num(t, "price")), 90., true, p.ink_muted)),
            );
        }
        let mut hold = card(&p);
        for (i, h) in holders.iter().take(20).enumerate() {
            hold = hold.child(
                plain_row(&p, i > 0)
                    .child(grow(s(h, "name"), p.ink))
                    .child(cell(fmt_big(num(h, "shares"), ""), 80., true, p.ink_soft))
                    .child(div().w(px(80.)).flex().justify_end().child(change_el(&p, num(h, "changePct"), false)))
                    .child(cell(fmt_big(num(h, "value"), "$"), 90., true, p.ink_muted)),
            );
        }
        let inst = num(&v, "institutionalPct").map(|x| format!("Institutions own {} of the shares.", fmt_pct(Some(x), false)));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(section_heading(&p, "Insider trades", Some(insiders.len().min(20)), None))
            .child(if insiders.is_empty() { muted(&p, "No recent insider trades.") } else { ins.into_any_element() })
            .child(section_heading(&p, "Largest institutional holders", None, inst.as_deref()))
            .child(if holders.is_empty() { muted(&p, "No holder data.") } else { hold.into_any_element() })
            .into_any_element()
    }

    // ---- Portfolio --------------------------------------------------------

    fn finance_portfolio(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let practice = read(|s| s.practice);
        let picker = segmented("fin_book", &[(false, "What I own", None), (true, "Practice", None)], &practice, &p, cx, |_t, v, _w, cx| {
            with(|s| s.practice = v);
            cx.notify();
        });
        let body = if practice { self.practice_view(window, cx) } else { self.holdings_view(window, cx) };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(div().flex().child(picker))
            .child(body)
            .child(self.alerts_view(window, cx))
            .into_any_element()
    }

    fn holdings_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, "/api/finance/portfolio") {
            None => return muted(&p, "Loading your holdings…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(v)) => v,
        };
        let holdings = v.get("holdings").and_then(Value::as_array).cloned().unwrap_or_default();
        let quotes = read(|s| s.quotes.clone());
        let busy = read(|s| s.busy);
        let t = totals(&holdings, &quotes);
        let priced = all_priced(&holdings, &quotes);
        // Without a price the totals would read as if the holding were worth nothing.
        let tile = |label: &str, cents: i64, signed: bool, color: Rgba| {
            if priced { self.stat_tile(label, fmt_cents(cents, signed), "", color) } else { self.stat_tile(label, "–".into(), "", p.ink_muted) }
        };

        let summary = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(12.))
            .child(tile("Value", t.value, false, p.ink))
            .child(tile("Today", t.day, true, gain_color(&p, t.day)))
            .child(match t.cost {
                Some(c) => tile("Total gain", t.value - c, true, gain_color(&p, t.value - c)),
                None => self.stat_tile("Total gain", "–".into(), "Add an average cost to every holding to see this.", p.ink_muted),
            });

        // Removing a holding and its gain must stay reachable, so the detail columns give way.
        let narrow = read(|s| s.narrow);
        let mut table = card(&p).child(
            header_row(&p)
                .child(cell("Symbol", 70., false, p.ink_muted).when(narrow, |d| d.flex_1()))
                .children((!narrow).then(|| grow(String::new(), p.ink_muted)))
                .child(cell("Shares", 60., true, p.ink_muted))
                .children((!narrow).then(|| cell("Avg cost", 90., true, p.ink_muted)))
                .children((!narrow).then(|| cell("Price", 90., true, p.ink_muted)))
                .child(cell("Value", 90., true, p.ink_muted))
                .child(cell("Gain", 90., true, p.ink_muted))
                .child(div().w(px(150.))),
        );
        for (i, h) in holdings.iter().enumerate() {
            let sym = s(h, "symbol");
            let shares = num(h, "shares").unwrap_or(0.0);
            let q = quotes.get(&sym);
            let price = q.and_then(|q| num(q, "price"));
            let value = price.map(|pr| cents(pr * shares));
            let gain = value.zip(num(h, "cost")).map(|(v, c)| v - cents(c * shares));
            let rest: Vec<Value> = holdings.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect();
            let mut actions = div().w(px(150.)).flex().flex_row().justify_end().gap(px(4.));
            actions = actions.child(ask_button(format!("fin_hdel_{i}"), "Remove", Confirm {
                title: format!("Remove {}?", quoted(&sym)).into(),
                body: "It goes from this list, with its shares and cost. Nothing is sold.".into(),
                keep: "Keep it".into(),
                confirm: "Remove it".into(),
                action: act(move |this, _, cx| {
                    send(this.api.clone(), Method::Put, "/api/finance/portfolio".into(), json!({ "holdings": rest }), "/api/finance/portfolio", no_note);
                    cx.notify();
                }),
            }, &p, cx));
            table = table.child(
                plain_row(&p, true)
                    .child(cell(sym.clone(), 70., false, p.ink).font_weight(FontWeight::MEDIUM).when(narrow, |d| d.flex_1()))
                    .children((!narrow).then(|| grow(q.map(|q| s(q, "name")).unwrap_or_default(), p.ink_soft)))
                    .child(cell(fmt_shares(shares), 60., true, p.ink))
                    .children((!narrow).then(|| cell(fmt_usd(num(h, "cost")), 90., true, p.ink_muted)))
                    .children((!narrow).then(|| cell(fmt_price(price), 90., true, p.ink)))
                    .child(cell(value.map_or("–".into(), |v| fmt_cents(v, false)), 90., true, p.ink))
                    .child(cell(gain.map_or("–".into(), |g| fmt_cents(g, true)), 90., true, gain.map_or(p.ink_muted, |g| gain_color(&p, g))))
                    .child(actions),
            );
        }
        if holdings.is_empty() {
            table = table.child(plain_row(&p, true).child(grow("Nothing here yet. Add what you own below; it stays on this computer.".into(), p.ink_muted)));
        }

        let (fs, fsh, fc) = (field("h_sym", "Symbol", window, cx), field("h_shares", "Shares", window, cx), field("h_cost", "Avg cost (optional)", window, cx));
        let add = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().w(px(110.)).child(widgets::input_box(&p, &fs)))
            .child(div().w(px(110.)).child(widgets::input_box(&p, &fsh)))
            .child(div().w(px(160.)).child(widgets::input_box(&p, &fc)))
            .child(vbtn("fin_hadd", Some(IconName::Plus), "Add holding", VBtn::Primary, busy, &p, cx, move |this, w, cx| {
                let sym = field_text("h_sym", cx).to_uppercase();
                let shares = parse_amount(&field_text("h_shares", cx));
                let cost_txt = field_text("h_cost", cx);
                let cost = parse_amount(&cost_txt);
                let (Some(shares), false) = (shares, sym.is_empty()) else {
                    with(|s| s.error = Some("Enter a symbol and a number of shares.".into()));
                    cx.notify();
                    return;
                };
                if !cost_txt.is_empty() && cost.is_none() {
                    with(|s| s.error = Some("The average cost should be a price, like 182.50.".into()));
                    cx.notify();
                    return;
                }
                // Adding a symbol you already hold replaces that line.
                let mut list: Vec<Value> = holdings.iter().filter(|h| s(h, "symbol") != sym).cloned().collect();
                list.push(json!({ "symbol": sym, "shares": shares, "cost": cost }));
                send(this.api.clone(), Method::Put, "/api/finance/portfolio".into(), json!({ "holdings": list }), "/api/finance/portfolio", no_note);
                clear_fields(&["h_sym", "h_shares", "h_cost"], w, cx);
                cx.notify();
            }));
        div().flex().flex_col().gap(px(12.)).w_full().child(summary).child(table).child(add).into_any_element()
    }

    fn practice_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let v = match cached(&self.api, "/api/finance/practice") {
            None => return muted(&p, "Loading practice money…"),
            Some(Err(e)) => return muted(&p, &e),
            Some(Ok(v)) => v,
        };
        let (quotes, busy, buy, limit_order) = read(|s| (s.quotes.clone(), s.busy, s.buy, s.limit_order));
        let positions = v.get("positions").and_then(Value::as_array).cloned().unwrap_or_default();
        let orders = v.get("orders").and_then(Value::as_array).cloned().unwrap_or_default();
        let cash = cents(num(&v, "cash").unwrap_or(0.0));
        let start = cents(num(&v, "start").unwrap_or(0.0));
        let invested = totals(&positions, &quotes).value;
        let total = cash + invested;
        let priced = all_priced(&positions, &quotes);
        let (total_text, since) = if priced {
            (fmt_cents(total, false), format!("{} since you started", fmt_cents(total - start, true)))
        } else {
            ("–".into(), String::new())
        };

        let summary = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(12.))
            .child(self.stat_tile("Practice money", total_text, &since, p.ink))
            .child(self.stat_tile("Cash", fmt_cents(cash, false), "", p.ink))
            .child(self.stat_tile("Invested", if priced { fmt_cents(invested, false) } else { "–".into() }, "", p.ink))
            .child(self.stat_tile("Started with", fmt_cents(start, false), "", p.ink_muted));

        let (fs, fsh, fl) = (field("o_sym", "Symbol", window, cx), field("o_shares", "Shares", window, cx), field("o_limit", "Limit price", window, cx));
        let mut form = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(segmented("fin_side", &[(true, "Buy", None), (false, "Sell", None)], &buy, &p, cx, |_t, v, _w, cx| {
                with(|s| s.buy = v);
                cx.notify();
            }))
            .child(div().w(px(100.)).child(widgets::input_box(&p, &fs)))
            .child(div().w(px(100.)).child(widgets::input_box(&p, &fsh)))
            .child(segmented("fin_otype", &[(false, "At market", None), (true, "Limit", None)], &limit_order, &p, cx, |_t, v, _w, cx| {
                with(|s| s.limit_order = v);
                cx.notify();
            }));
        if limit_order {
            form = form.child(div().w(px(120.)).child(widgets::input_box(&p, &fl)));
        }
        form = form.child(vbtn("fin_order", None, "Place practice order", VBtn::Primary, busy, &p, cx, move |this, w, cx| {
            let sym = field_text("o_sym", cx).to_uppercase();
            let Some(shares) = parse_amount(&field_text("o_shares", cx)).filter(|_| !sym.is_empty()) else {
                with(|s| s.error = Some("Enter a symbol and a number of shares.".into()));
                cx.notify();
                return;
            };
            let limit = if limit_order {
                match parse_amount(&field_text("o_limit", cx)) {
                    Some(l) => Some(l),
                    None => {
                        with(|s| s.error = Some("Enter the limit price.".into()));
                        cx.notify();
                        return;
                    }
                }
            } else {
                None
            };
            let body = json!({ "symbol": sym, "side": if buy { "buy" } else { "sell" }, "type": if limit_order { "limit" } else { "market" }, "shares": shares, "limit": limit });
            send(this.api.clone(), Method::Post, "/api/finance/practice/order".into(), body, "/api/finance/practice", order_note);
            clear_fields(&["o_sym", "o_shares", "o_limit"], w, cx);
            cx.notify();
        }));

        let mut pos = card(&p);
        for (i, h) in positions.iter().enumerate() {
            let sym = s(h, "symbol");
            let shares = num(h, "shares").unwrap_or(0.0);
            let price = quotes.get(&sym).and_then(|q| num(q, "price"));
            let value = price.map(|pr| cents(pr * shares));
            let gain = value.zip(num(h, "cost")).map(|(v, c)| v - cents(c * shares));
            pos = pos.child(
                plain_row(&p, i > 0)
                    .child(cell(sym, 70., false, p.ink).font_weight(FontWeight::MEDIUM))
                    .child(grow(format!("{} shares at {}", fmt_shares(shares), fmt_usd(num(h, "cost"))), p.ink_soft))
                    .child(cell(value.map_or("–".into(), |v| fmt_cents(v, false)), 100., true, p.ink))
                    .child(cell(gain.map_or("–".into(), |g| fmt_cents(g, true)), 100., true, gain.map_or(p.ink_muted, |g| gain_color(&p, g)))),
            );
        }

        let mut ord = card(&p);
        for (i, o) in orders.iter().take(30).enumerate() {
            let status = s(o, "status");
            let id = s(o, "id");
            let what = format!(
                "{} {} {}{}",
                if s(o, "side") == "sell" { "Sell" } else { "Buy" },
                fmt_shares(num(o, "shares").unwrap_or(0.0)),
                s(o, "symbol"),
                match (status.as_str(), num(o, "price"), num(o, "limit")) {
                    ("filled", Some(pr), _) => format!(" at {}", fmt_usd(Some(pr))),
                    (_, _, Some(l)) => format!(", limit {}", fmt_usd(Some(l))),
                    _ => String::new(),
                }
            );
            let label = match status.as_str() {
                "filled" => "Filled",
                "open" => "Waiting",
                "cancelled" => "Cancelled",
                _ => "Didn't go through",
            };
            let mut r = plain_row(&p, i > 0)
                .child(cell(rel_time(o.get("created").and_then(Value::as_i64).unwrap_or(0)), 80., false, p.ink_muted))
                .child(grow(what, p.ink))
                .child(cell(label, 120., true, if status == "rejected" { p.error_text() } else { p.ink_muted }));
            if status == "open" {
                r = r.child(vbtn(format!("fin_ocancel_{i}"), None, "Cancel", VBtn::Ghost, busy, &p, cx, move |this, _w, cx| {
                    send(this.api.clone(), Method::Delete, format!("/api/finance/practice/order/{}", enc(&id)), Value::Null, "/api/finance/practice", no_note);
                    cx.notify();
                }));
            }
            ord = ord.child(r);
        }

        let mut reset = div().flex().flex_row().gap(px(6.));
        reset = reset.child(ask_button("fin_reset", "Start over with $100,000", Confirm {
            title: "Start over with $100,000?".into(),
            body: "Your practice positions and orders are cleared for good.".into(),
            keep: "Keep going".into(),
            confirm: "Start over".into(),
            action: act(|this, _, cx| {
                send(this.api.clone(), Method::Post, "/api/finance/practice/reset".into(), json!({}), "/api/finance/practice", |_| {
                    Ok(Some("Practice money reset to $100,000.".into()))
                });
                cx.notify();
            }),
        }, &p, cx));

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(summary)
            .child(section_heading(&p, "Place an order", None, Some("Pretend money at real (delayed) prices. Nothing is bought for real.")))
            .child(form)
            .child(section_heading(&p, "Positions", Some(positions.len()), None))
            .child(if positions.is_empty() { muted(&p, "No practice positions yet.") } else { pos.into_any_element() })
            .child(section_heading(&p, "Orders", Some(orders.len()), None))
            .child(if orders.is_empty() { muted(&p, "No orders yet.") } else { ord.into_any_element() })
            .child(reset)
            .into_any_element()
    }

    fn alerts_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (busy, above) = read(|s| (s.busy, s.alert_above));
        let list = match cached(&self.api, "/api/finance/alerts") {
            None => muted(&p, "Loading alerts…"),
            Some(Err(e)) => muted(&p, &e),
            Some(Ok(v)) => {
                let alerts = v.as_array().cloned().unwrap_or_default();
                if alerts.is_empty() {
                    muted(&p, "No price alerts yet.")
                } else {
                    let mut c = card(&p);
                    for (i, a) in alerts.iter().enumerate() {
                        let id = s(a, "id");
                        let what = match (num(a, "above"), num(a, "below")) {
                            (Some(x), _) => format!("{} rises to {}", s(a, "symbol"), fmt_usd(Some(x))),
                            (_, Some(x)) => format!("{} falls to {}", s(a, "symbol"), fmt_usd(Some(x))),
                            _ => s(a, "symbol"),
                        };
                        let state = if a.get("triggered").is_some_and(|t| !t.is_null()) {
                            format!("Hit at {}", fmt_usd(num(a, "price")))
                        } else {
                            "Watching".into()
                        };
                        let mut r = plain_row(&p, i > 0).child(grow(what, p.ink)).child(cell(state, 120., true, p.ink_muted));
                        r = r.child(ask_button(format!("fin_adel_{i}"), "Delete", Confirm {
                            title: "Delete this alert?".into(),
                            body: "zWork stops watching this price.".into(),
                            keep: "Keep alert".into(),
                            confirm: "Delete alert".into(),
                            action: act(move |this, _, cx| {
                                send(this.api.clone(), Method::Delete, format!("/api/finance/alerts/{}", enc(&id)), Value::Null, "/api/finance/alerts", no_note);
                                cx.notify();
                            }),
                        }, &p, cx));
                        c = c.child(r);
                    }
                    c.into_any_element()
                }
            }
        };
        let (fs, fpr) = (field("a_sym", "Symbol", window, cx), field("a_price", "Price", window, cx));
        let form = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().w(px(100.)).child(widgets::input_box(&p, &fs)))
            .child(segmented("fin_adir", &[(true, "Rises to", None), (false, "Falls to", None)], &above, &p, cx, |_t, v, _w, cx| {
                with(|s| s.alert_above = v);
                cx.notify();
            }))
            .child(div().w(px(110.)).child(widgets::input_box(&p, &fpr)))
            .child(vbtn("fin_aadd", Some(IconName::Plus), "Add alert", VBtn::Secondary, busy, &p, cx, move |this, w, cx| {
                let sym = field_text("a_sym", cx).to_uppercase();
                let Some(price) = parse_amount(&field_text("a_price", cx)).filter(|_| !sym.is_empty()) else {
                    with(|s| s.error = Some("Enter a symbol and a price to watch for.".into()));
                    cx.notify();
                    return;
                };
                let body = if above { json!({ "symbol": sym, "above": price }) } else { json!({ "symbol": sym, "below": price }) };
                send(this.api.clone(), Method::Post, "/api/finance/alerts".into(), body, "/api/finance/alerts", no_note);
                clear_fields(&["a_sym", "a_price"], w, cx);
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .pt(px(8.))
            .child(section_heading(&p, "Price alerts", None, Some("Checked every 15 minutes while zWork is open. Alerts arrive in your Inbox.")))
            .child(form)
            .child(list)
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Small pieces
// ---------------------------------------------------------------------------

fn card(p: &Palette) -> Div {
    div().flex().flex_col().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).overflow_hidden()
}

fn plain_row(p: &Palette, border: bool) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .w_full()
        .px(px(16.))
        .py(px(9.))
        .when(border, |d| d.border_t_1().border_color(p.line_soft))
}

fn header_row(p: &Palette) -> Div {
    // Follows the card's 16px corner inside its 1px border.
    plain_row(p, false).py(px(8.)).rounded_t(px(15.)).bg(p.paper.blend(p.overlay_hover))
}

fn click_row<F>(id: String, border: bool, p: &Palette, cx: &mut Context<Root>, f: F) -> Stateful<Div>
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let hover = p.paper_raised.blend(p.overlay_hover);
    plain_row(p, border)
        .id(SharedString::from(id))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, w, cx| f(this, w, cx)))
}

fn cell(text: impl Into<SharedString>, w: f32, right: bool, color: Rgba) -> Div {
    div()
        .w(px(w))
        .flex_none()
        .flex()
        .when(right, |d| d.justify_end())
        .text_size(px(12.5))
        .text_color(color)
        .whitespace_nowrap()
        .overflow_hidden()
        .child(text.into())
}

fn grow(text: String, color: Rgba) -> Div {
    div().flex_1().min_w(px(0.)).text_size(px(12.5)).text_color(color).whitespace_nowrap().text_ellipsis().child(text)
}

fn muted(p: &Palette, text: &str) -> AnyElement {
    div().w_full().py(px(6.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child(text.to_string()).into_any_element()
}

fn str_or_dash(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) if !x.is_empty() => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => "–".into(),
    }
}

fn gain_color(p: &Palette, c: i64) -> Rgba {
    match c.signum() {
        1 => p.success_text(),
        -1 => p.error_text(),
        _ => p.ink_muted,
    }
}

/// "▲ +1.23%" in green or "▼ −0.40%" in red; the arrow carries the direction
/// for people who can't tell the colors apart.
fn change_el(p: &Palette, pct: Option<f64>, arrow: bool) -> AnyElement {
    let (color, mark) = match pct {
        Some(v) if v > 0.0 => (p.success_text(), "▲ "),
        Some(v) if v < 0.0 => (p.error_text(), "▼ "),
        _ => (p.ink_muted, ""),
    };
    div()
        .text_size(px(12.))
        .text_color(color)
        .whitespace_nowrap()
        .child(format!("{}{}", if arrow { mark } else { "" }, fmt_pct(pct, true)))
        .into_any_element()
}

fn banner(p: &Palette, text: &str, error: bool, cx: &mut Context<Root>) -> AnyElement {
    let tone = if error { p.error } else { p.success };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .w_full()
        .px(px(16.))
        .py(px(10.))
        .rounded(px(16.))
        .border_1()
        .border_color(alpha(tone, 0.3))
        .bg(alpha(tone, 0.10))
        .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink).child(text.to_string()))
        .child(vbtn("fin_banner_x", None, "Dismiss", VBtn::Ghost, false, p, cx, |_t, _w, cx| {
            with(|s| {
                s.error = None;
                s.notice = None;
            });
            cx.notify();
        }))
        .into_any_element()
}

/// The price line, drawn by the shared chart block.
fn price_chart(c: &Value, sym: &str, range: &str, p: &Palette) -> AnyElement {
    let pts: Vec<(i64, f64)> = c
        .get("points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pt| Some((pt.get("t")?.as_i64()?, num(pt, "c")?)))
        .collect();
    if pts.is_empty() {
        return muted(p, "No prices for this range.");
    }
    // shortcut: thins to about 250 points so the canvas stays fast; draw every point if the chart grows a zoom.
    let step = pts.len().div_ceil(250).max(1);
    let fmt = if matches!(range, "1d" | "5d") { "%b %-d %-I:%M %p" } else { "%b %-d, %Y" };
    let thin: Vec<&(i64, f64)> = pts.iter().step_by(step).collect();
    let spec = ChartSpec {
        kind: ChartType::Line,
        title: None,
        x: "Time".into(),
        series: vec![sym.to_string()],
        unit: Some("$".into()),
        labels: thin
            .iter()
            .map(|(t, _)| chrono::DateTime::from_timestamp(*t, 0).map(|d| d.with_timezone(&chrono::Local).format(fmt).to_string()).unwrap_or_default())
            .collect(),
        values: thin.iter().map(|(_, v)| vec![Some(*v)]).collect(),
    };
    crate::ui::ui_blocks_view::render_chart(&spec, p)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn money_formats() {
        assert_eq!(fmt_fixed(1234.5, 2), "1,234.50");
        assert_eq!(fmt_fixed(-0.004, 2), "0.00");
        assert_eq!(fmt_fixed(-1234567.891, 2), "−1,234,567.89");
        assert_eq!(fmt_price(None), "–");
        assert_eq!(fmt_cents(123456, false), "$1,234.56");
        assert_eq!(fmt_cents(-500, true), "−$5.00");
        assert_eq!(fmt_cents(5, true), "+$0.05");
        assert_eq!(fmt_cents(0, true), "$0.00");
        assert_eq!(fmt_big(Some(2.345e12), "$"), "$2.35T");
        assert_eq!(fmt_big(Some(-1.2e9), "$"), "−$1.20B");
        assert_eq!(fmt_big(Some(512.0), ""), "512");
        assert_eq!(fmt_pct(Some(1.234), true), "+1.23%");
        assert_eq!(fmt_pct(Some(-0.4), true), "−0.40%");
        assert_eq!(fmt_shares(10.0), "10");
        assert_eq!(fmt_shares(0.125), "0.125");
        assert_eq!(fmt_shares(1500.5), "1,500.5");
    }

    #[test]
    fn parses_amounts() {
        assert_eq!(parse_amount("1,200"), Some(1200.0));
        assert_eq!(parse_amount("$12.50"), Some(12.5));
        assert_eq!(parse_amount("0"), None);
        assert_eq!(parse_amount("-3"), None);
        assert_eq!(parse_amount("abc"), None);
        assert_eq!(parse_amount("NaN"), None);
    }

    #[test]
    fn totals_add_up_in_cents() {
        let quotes: HashMap<String, Value> = [
            ("A".to_string(), json!({ "price": 0.1, "change": -0.01 })),
            ("B".to_string(), json!({ "price": 0.2, "change": 0.03 })),
        ]
        .into();
        // 0.1 + 0.2 in floats is 0.30000000000000004; in cents it's 30.
        let h = vec![json!({ "symbol": "A", "shares": 1, "cost": 0.05 }), json!({ "symbol": "B", "shares": 1, "cost": 0.25 })];
        assert_eq!(totals(&h, &quotes), Totals { value: 30, day: 2, cost: Some(30) });
        let missing_cost = vec![json!({ "symbol": "A", "shares": 3, "cost": null })];
        assert_eq!(totals(&missing_cost, &quotes), Totals { value: 30, day: -3, cost: None });
        assert!(all_priced(&h, &quotes) && all_priced(&[], &quotes));
        assert!(!all_priced(&[json!({ "symbol": "A", "shares": 1 }), json!({ "symbol": "NOPE", "shares": 1 })], &quotes));
        assert_eq!(short_date("2026-12-22"), "Tue, Dec 22");
        assert_eq!(short_date("soon"), "soon");
    }

    #[test]
    fn movers_merge_share_classes() {
        let rows = vec![
            json!({ "symbol": "GOOGL", "name": "Alphabet (Class A)", "changePct": 3.0 }),
            json!({ "symbol": "GOOG", "name": "Alphabet (Class C)", "changePct": 2.9 }),
            json!({ "symbol": "X", "name": "X Corp", "changePct": 5.0 }),
            json!({ "symbol": "Y", "name": "Y Corp", "changePct": -2.0 }),
            json!({ "symbol": "Z", "name": "Z Corp", "changePct": null }),
        ];
        let up: Vec<String> = movers(&rows, true).iter().map(|r| s(r, "symbol")).collect();
        assert_eq!(up, ["X", "GOOGL"]);
        let down: Vec<String> = movers(&rows, false).iter().map(|r| s(r, "symbol")).collect();
        assert_eq!(down, ["Y"]);
    }

    #[test]
    fn helpers() {
        assert!(is_index("^GSPC") && is_index("CL=F") && !is_index("AAPL"));
        let syms: Vec<String> = (0..45).map(|i| format!("S{i}")).collect();
        let b = quote_batches(&syms);
        assert_eq!(b.len(), 3);
        assert_eq!(b[2], "S40,S41,S42,S43,S44");
        assert_eq!(form_description("10-K/A"), "Annual report");
        assert_eq!(form_description("XYZ"), "Filing");
        assert_eq!(order_note(&json!({ "orders": [{ "symbol": "AAPL", "side": "buy", "shares": 2, "status": "filled", "price": 190 }] })).unwrap().unwrap(), "Practice order filled: Buy 2 AAPL at $190.00.");
        assert!(order_note(&json!({ "orders": [{ "status": "rejected", "note": "Not enough cash." }] })).is_err());
    }
}
