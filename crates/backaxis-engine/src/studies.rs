//! Chart studies (overlays and oscillator panes) computed on the fly from cached candles.

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::builder::{period, Smoothing};
use crate::error::Result;
use crate::frame::Frame;
use crate::indicators as ind;
use crate::num::{fmt_g, json_num, py_float, py_round, py_str};

type Params = Map<String, Value>;

#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    #[serde(rename = "type")]
    pub kind: String,
    pub params: Params,
}

fn vals(v: &[f64]) -> Value {
    v.iter().map(|x| json_num(py_round(*x, 6))).collect()
}

fn lines(items: &[(&str, &[f64])]) -> Value {
    items.iter().map(|(n, v)| json!({"name": n, "values": vals(v)})).collect()
}

fn overlay(id: &str, name: String, band: bool, items: &[(&str, &[f64])]) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), json!(id));
    out.insert("name".into(), json!(name));
    if band {
        out.insert("band".into(), json!(true));
    }
    out.insert("lines".into(), lines(items));
    Value::Object(out)
}

fn pane(id: &str, name: String, levels: &[i64], items: &[(&str, &[f64])]) -> Value {
    json!({"id": id, "name": name, "levels": levels, "lines": lines(items)})
}

pub fn compute(df: &Frame, items: &[Item]) -> Result<Value> {
    use Smoothing::{Rolling, Span, Wilder};
    let (h, l, c) = (&df.high[..], &df.low[..], &df.close[..]);
    let (mut overlays, mut oscillators) = (Vec::new(), Vec::new());
    for it in items {
        let p = &it.params;
        let n = |key: &str, default: i64, kind: Smoothing| period(p.get(key).unwrap_or(&json!(default)), kind);
        let f = |key: &str, default: f64| p.get(key).map_or(Ok(default), py_float);
        let bands = |id: &str, name: String, up: &[f64], mid: &[f64], lo: &[f64]| {
            overlay(id, name, true, &[("Upper", up), ("Middle", mid), ("Lower", lo)])
        };
        match it.kind.as_str() {
            "sma" => {
                let n = n("period", 50, Rolling)?;
                let name = format!("SMA {n}");
                overlays.push(overlay(&format!("sma{n}"), name.clone(), false, &[(&name, &ind::sma(c, n))]));
            }
            "ema" => {
                let n = n("period", 21, Span)?;
                let name = format!("EMA {n}");
                overlays.push(overlay(&format!("ema{n}"), name.clone(), false, &[(&name, &ind::ema(c, n))]));
            }
            "bollinger" => {
                let (n, k) = (n("period", 20, Rolling)?, f("std", 2.0)?);
                let [lo, mid, up] = ind::bollinger(c, n, k);
                overlays.push(bands("bb", format!("BB {n} {}", fmt_g(k)), &up, &mid, &lo));
            }
            "donchian" => {
                let n = n("period", 20, Rolling)?;
                let [up, lo] = ind::donchian(h, l, n);
                overlays.push(overlay("dc", format!("Donchian {n}"), true, &[("Upper", &up), ("Lower", &lo)]));
            }
            "keltner" => {
                let (len, k) = (n("period", 20, Span)?, f("mult", 2.0)?);
                let [lo, mid, up] = ind::keltner(h, l, c, len, k, n("atr_period", 10, Wilder)?);
                overlays.push(bands("kc", format!("Keltner {len} {}", fmt_g(k)), &up, &mid, &lo));
            }
            "vwap" => {
                let anchor = p.get("anchor").map_or("session".into(), py_str);
                let v = ind::vwap(df, ind::Anchor::parse(&anchor), n("period", 20, Rolling)?);
                overlays.push(overlay("vwap", format!("VWAP ({anchor})"), false, &[("VWAP", &v)]));
            }
            "supertrend" => {
                let (n, k) = (n("period", 10, Wilder)?, f("mult", 3.0)?);
                let [line, _] = ind::supertrend(h, l, c, n, k);
                overlays.push(overlay("st", format!("SuperTrend {n} {}", fmt_g(k)), false, &[("SuperTrend", &line)]));
            }
            "atr_bands" => {
                let (n, k) = (n("period", 14, Wilder)?, f("mult", 2.0)?);
                let a = ind::atr(h, l, c, n);
                let up: Vec<f64> = c.iter().zip(&a).map(|(c, a)| c + k * a).collect();
                let lo: Vec<f64> = c.iter().zip(&a).map(|(c, a)| c - k * a).collect();
                let name = format!("ATR bands {n} {}", fmt_g(k));
                overlays.push(overlay("atrb", name, true, &[("Upper", &up), ("Lower", &lo)]));
            }
            "rsi" => {
                let n = n("period", 14, Wilder)?;
                oscillators.push(pane("rsi", format!("RSI {n}"), &[30, 70], &[("RSI", &ind::rsi(c, n))]));
            }
            "macd" => {
                let [m, s, hist] = ind::macd(c, n("fast", 12, Span)?, n("slow", 26, Span)?, n("signal", 9, Span)?);
                let mut out = pane("macd", "MACD".into(), &[0], &[("MACD", &m), ("Signal", &s)]);
                out["histogram"] = vals(&hist);
                oscillators.push(out);
            }
            "stochastic" => {
                let [k, d] =
                    ind::stochastic(h, l, c, n("k", 14, Rolling)?, n("d", 3, Rolling)?, n("smooth", 3, Rolling)?);
                oscillators.push(pane("stoch", "Stochastic".into(), &[20, 80], &[("%K", &k), ("%D", &d)]));
            }
            "adx" => {
                let [a, pdi, mdi] = ind::adx(h, l, c, n("period", 14, Wilder)?);
                oscillators.push(pane("adx", "ADX".into(), &[20, 25], &[("ADX", &a), ("+DI", &pdi), ("-DI", &mdi)]));
            }
            "atr" => {
                let n = n("period", 14, Wilder)?;
                oscillators.push(pane("atr", format!("ATR {n}"), &[], &[("ATR", &ind::atr(h, l, c, n))]));
            }
            _ => {}
        }
    }
    Ok(json!({"overlays": overlays, "oscillators": oscillators}))
}
