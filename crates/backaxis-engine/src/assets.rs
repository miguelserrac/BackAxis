//! Asset-class detection and professional defaults: annualization, execution costs, currency,
//! price precision and exchange time zone.

use serde::Serialize;

use crate::calendar::day;
use crate::num::median;

const CRYPTO_BASES: [&str; 27] = [
    "BTC", "ETH", "SOL", "BNB", "XRP", "ADA", "DOGE", "AVAX", "DOT", "LINK", "MATIC", "LTC", "TRX", "TON", "SHIB",
    "ATOM", "XLM", "BCH", "NEAR", "APT", "ARB", "OP", "UNI", "ETC", "FIL", "SUI", "PEPE",
];

const EURO_SUFFIXES: [&str; 11] = [".MC", ".DE", ".PA", ".AS", ".MI", ".BR", ".LS", ".VI", ".HE", ".IR", ".F"];

/// Exchange time zone by ticker suffix.
const SUFFIX_TZ: [(&str, &str); 26] = [
    (".MC", "Europe/Madrid"),
    (".DE", "Europe/Berlin"),
    (".F", "Europe/Berlin"),
    (".PA", "Europe/Paris"),
    (".AS", "Europe/Amsterdam"),
    (".MI", "Europe/Rome"),
    (".BR", "Europe/Brussels"),
    (".LS", "Europe/Lisbon"),
    (".VI", "Europe/Vienna"),
    (".HE", "Europe/Helsinki"),
    (".IR", "Europe/Dublin"),
    (".L", "Europe/London"),
    (".SW", "Europe/Zurich"),
    (".ST", "Europe/Stockholm"),
    (".OL", "Europe/Oslo"),
    (".CO", "Europe/Copenhagen"),
    (".T", "Asia/Tokyo"),
    (".HK", "Asia/Hong_Kong"),
    (".SS", "Asia/Shanghai"),
    (".SZ", "Asia/Shanghai"),
    (".AX", "Australia/Sydney"),
    (".TO", "America/Toronto"),
    (".V", "America/Toronto"),
    (".SA", "America/Sao_Paulo"),
    (".MX", "America/Mexico_City"),
    (".NS", "Asia/Kolkata"),
];

const MORE_SUFFIX_TZ: [(&str, &str); 2] = [(".BO", "Asia/Kolkata"), (".KS", "Asia/Seoul")];

/// Indices that trade outside New York: time zone and currency.
const INDEX_INFO: [(&str, &str, &str); 7] = [
    ("^IBEX", "Europe/Madrid", "EUR"),
    ("^GDAXI", "Europe/Berlin", "EUR"),
    ("^STOXX50E", "Europe/Berlin", "EUR"),
    ("^FCHI", "Europe/Paris", "EUR"),
    ("^FTSE", "Europe/London", "GBP"),
    ("^N225", "Asia/Tokyo", "JPY"),
    ("^HSI", "Asia/Hong_Kong", "USD"),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AssetProfile {
    pub symbol: String,
    /// `equity`, `index`, `forex`, `crypto` or `future`.
    pub asset_class: &'static str,
    pub currency: String,
    pub currency_symbol: String,
    pub price_decimals: u32,
    /// Days per year with trading sessions.
    pub trading_days: u32,
    /// Costs in percent; borrow and funding rates are annual.
    pub commission_taker: f64,
    pub commission_maker: f64,
    pub spread: f64,
    pub slippage: f64,
    pub borrow_rate: f64,
    pub funding_rate: f64,
    pub benchmark: String,
    pub timezone: &'static str,
}

fn norm(symbol: &str) -> String {
    symbol.trim().to_uppercase()
}

/// Cache spelling of a symbol: upper case, except the name of an imported CSV.
pub fn normalize_symbol(symbol: &str) -> String {
    let s = symbol.trim();
    if s.to_uppercase().starts_with("CSV:") {
        return format!("CSV:{}", s[4..].trim());
    }
    s.to_uppercase()
}

pub fn is_demo(symbol: &str) -> bool {
    norm(symbol).starts_with("DEMO:")
}

pub fn classify(symbol: &str) -> &'static str {
    let s = norm(symbol);
    if s.starts_with("CSV:") {
        return "equity";
    }
    if s.starts_with("DEMO:") {
        return if s.contains("CRYPTO") { "crypto" } else { "index" };
    }
    if s.contains('/') {
        return "crypto";
    }
    if s.ends_with("=X") {
        return "forex";
    }
    if s.ends_with("=F") {
        return "future";
    }
    if s.starts_with('^') {
        return "index";
    }
    match s.split_once('-') {
        Some((base, "USD" | "USDT" | "EUR" | "BTC")) if CRYPTO_BASES.contains(&base) => "crypto",
        _ => "equity",
    }
}

fn currency(symbol: &str, class: &str) -> String {
    let s = norm(symbol);
    let index = INDEX_INFO.iter().find(|i| i.0 == s);
    match class {
        "crypto" => {
            let quote = s.rsplit(if s.contains('/') { '/' } else { '-' }).next().unwrap_or("");
            if quote.is_empty() { "USD" } else { quote }.to_string()
        }
        "forex" => {
            let pair: Vec<char> = s.replace("=X", "").chars().collect();
            if pair.len() >= 6 {
                pair[3..6].iter().collect()
            } else {
                "USD".into()
            }
        }
        _ if EURO_SUFFIXES.iter().any(|x| s.ends_with(x)) => "EUR".into(),
        _ if s.ends_with(".L") => "GBP".into(),
        _ if s.ends_with(".T") => "JPY".into(),
        _ => index.map_or("USD", |i| i.2).into(),
    }
}

/// IANA time zone of the exchange session (`UTC` for 24/7 crypto and for forex).
pub fn market_timezone(symbol: &str) -> &'static str {
    let s = norm(symbol);
    if matches!(classify(&s), "crypto" | "forex") || s.starts_with("CSV:") || s.starts_with("DEMO:") {
        return "UTC";
    }
    if let Some(i) = INDEX_INFO.iter().find(|i| i.0 == s) {
        return i.1;
    }
    let by_suffix = SUFFIX_TZ.iter().chain(&MORE_SUFFIX_TZ).find(|(x, _)| s.ends_with(x));
    by_suffix.map_or("America/New_York", |x| x.1)
}

fn currency_symbol(code: &str) -> &str {
    match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "USDT" => "₮",
        "BTC" => "₿",
        other => other,
    }
}

pub fn profile(symbol: &str, last_price: Option<f64>) -> AssetProfile {
    let class = classify(symbol);
    let ([taker, maker, spread, slippage, borrow], days, bench) = match class {
        "equity" => ([0.05, 0.05, 0.02, 0.02, 3.0], 252, "SPY"),
        "index" => ([0.0, 0.0, 0.03, 0.01, 2.0], 252, "^GSPC"),
        "forex" => ([0.0, 0.0, 0.01, 0.005, 0.0], 260, "EURUSD=X"),
        "crypto" => ([0.10, 0.08, 0.02, 0.05, 0.0], 365, "BTC-USD"),
        _ => ([0.02, 0.02, 0.02, 0.02, 0.0], 252, "^GSPC"),
    };
    let demo = is_demo(symbol);
    let cur = if demo { "USD".to_string() } else { currency(symbol, class) };
    let price_decimals = match (class, last_price) {
        ("forex", _) => {
            if cur == "JPY" {
                3
            } else {
                5
            }
        }
        ("crypto", Some(p)) => {
            if p >= 100.0 {
                2
            } else if p >= 1.0 {
                4
            } else {
                6
            }
        }
        _ => 2,
    };
    let benchmark = if demo {
        norm(symbol) // stays offline: the demo series is its own benchmark
    } else if class == "crypto" && symbol.contains('/') {
        "BTC/USDT".into()
    } else {
        bench.into()
    };
    AssetProfile {
        symbol: symbol.into(),
        asset_class: class,
        currency_symbol: currency_symbol(&cur).into(),
        currency: cur,
        price_decimals,
        trading_days: days,
        commission_taker: taker,
        commission_maker: maker,
        spread,
        slippage,
        borrow_rate: borrow,
        funding_rate: 0.0,
        benchmark,
        timezone: market_timezone(symbol),
    }
}

/// Trading days per year × observed bars per trading day (robust for intraday).
pub fn periods_per_year(ts: &[i64], trading_days: u32) -> f64 {
    let days = f64::from(trading_days);
    if ts.len() < 2 {
        return days;
    }
    let mut per_day: Vec<f64> = Vec::new();
    let mut last = None;
    for t in ts {
        if last == Some(day(*t)) {
            if let Some(n) = per_day.last_mut() {
                *n += 1.0;
            }
        } else {
            per_day.push(1.0);
            last = Some(day(*t));
        }
    }
    let (first, end) = (ts[0], ts[ts.len() - 1]);
    if per_day.len() >= 3 {
        let span = (day(end) - day(first)).max(1) as f64;
        // Weekly (or sparser) data: fall back to the observed frequency.
        if (per_day.len() as f64 / span) < 1.0 / 3.5 {
            let years = (end - first) as f64 / (365.25 * 86_400.0);
            return if years > 0.0 { (ts.len() - 1) as f64 / years } else { days };
        }
    }
    days * median(&per_day).max(1.0)
}

/// Where the candles of a symbol come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Csv,
    Demo,
    /// Exchange pairs such as `BTC/USDT`.
    Crypto,
    Yahoo,
}

pub fn detect_source(symbol: &str) -> Source {
    let s = norm(symbol);
    if s.starts_with("CSV:") {
        Source::Csv
    } else if s.starts_with("DEMO:") {
        Source::Demo
    } else if s.contains('/') {
        Source::Crypto
    } else {
        Source::Yahoo
    }
}

pub const TOTAL_RETURN: &str = "total_return";
pub const PRICE_RETURN: &str = "price_return";

/// Adjustment that applies to a symbol; `None` when its provider has a single mode.
pub fn resolve_adjustment(symbol: &str, adjustment: Option<&str>) -> Option<&'static str> {
    let supported = detect_source(symbol) == Source::Yahoo && matches!(classify(symbol), "equity" | "index" | "future");
    supported.then_some(if adjustment == Some(PRICE_RETURN) { PRICE_RETURN } else { TOTAL_RETURN })
}
