//! Indicators, strategies and the Strategy Builder against the reference.

mod common;

use std::sync::Arc;

use backaxis_engine::builder;
use backaxis_engine::error::Error;
use backaxis_engine::frame::{align, Frame};
use backaxis_engine::indicators as ind;
use backaxis_engine::strategies::{self, Line, Params, Signals, StrategyCtx, STRATEGIES};
use common::*;
use serde_json::{json, Value};

fn indicator(df: &Frame, name: &str, p: &Value) -> Vec<Vec<f64>> {
    let n = |k: &str| p[k].as_u64().expect("period") as usize;
    let f = |k: &str| p[k].as_f64().expect("number");
    let (h, l, c) = (&df.high, &df.low, &df.close);
    match name {
        "sma" => vec![ind::sma(c, n("n"))],
        "ema" => vec![ind::ema(c, n("n"))],
        "wma" => vec![ind::wma(c, n("n"))],
        "rsi" => vec![ind::rsi(c, n("n"))],
        "bollinger" => ind::bollinger(c, n("n"), f("k")).into(),
        "macd" => ind::macd(c, n("fast"), n("slow"), n("signal")).into(),
        "donchian" => ind::donchian(h, l, n("n")).into(),
        "true_range" => vec![ind::true_range(h, l, c)],
        "atr" => vec![ind::atr(h, l, c, n("n"))],
        "adx" => ind::adx(h, l, c, n("n")).into(),
        "keltner" => ind::keltner(h, l, c, n("n"), f("mult"), n("atr_n")).into(),
        "supertrend" => ind::supertrend(h, l, c, n("n"), f("mult")).into(),
        "stochastic" => ind::stochastic(h, l, c, n("k"), n("d"), n("smooth")).into(),
        "stoch_rsi" => ind::stoch_rsi(c, n("rsi_n"), n("stoch_n"), n("k"), n("d")).into(),
        "vwap" => vec![ind::vwap(df, ind::Anchor::parse(p["anchor"].as_str().unwrap()), n("n"))],
        "relative_volume" => vec![ind::relative_volume(&df.volume, n("n"))],
        "rolling_vol" => vec![ind::rolling_vol(c, n("n"))],
        "heikin_ashi" => ind::heikin_ashi(df).into(),
        other => panic!("unknown indicator {other}"),
    }
}

#[test]
fn indicators_match_reference() {
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    for row in rows(&fixture("indicators")) {
        let (name, func) = (row["series"].as_str().unwrap(), row["fn"].as_str().unwrap());
        let df = series.get(name);
        let path = format!("{name}/{func}{}", row["params"]);
        let ours: Value = if func == "cross" {
            let (a, b, c) = (ind::sma(&df.close, 5), ind::sma(&df.close, 20), &df.close);
            let level = dec(&row["level"]);
            json!([
                on(&ind::cross_above(&a, &b)),
                on(&ind::cross_below(&a, &b)),
                on(&ind::cross_above(c, level)),
                on(&ind::cross_below(c, level))
            ])
        } else {
            indicator(&df, func, &row["params"]).iter().map(|v| enc_all(v)).collect()
        };
        if row.get("error").is_some() {
            d.check(&path, &row["error"], &ours);
        } else {
            d.check(&path, &row["ok"], &ours);
        }
    }
    d.finish("indicators");
}

fn lines(v: &[Line], style: bool) -> Value {
    v.iter()
        .map(|l| {
            let mut o = json!({"name": l.name, "color": l.color, "values": enc_all(&l.values)});
            if style {
                o["style"] = json!(l.style);
            }
            o
        })
        .collect()
}

fn signals(s: &Signals) -> Value {
    json!({
        "entries": on(&s.entries),
        "exits": on(&s.exits),
        "short_entries": on(s.short_entries.as_ref().unwrap()),
        "short_exits": on(s.short_exits.as_ref().unwrap()),
    })
}

#[test]
fn strategies_match_reference() {
    let data = fixture("strategies");
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    let described: Value = STRATEGIES.iter().map(|s| s.describe()).collect();
    d.check("describe", &data[0]["describe"], &described);
    for row in &rows(&data)[1..] {
        let name = row["series"].as_str().unwrap();
        let df = series.get(name);
        let strategy = strategies::find(row["strategy"].as_str().unwrap()).unwrap();
        let params: Params = row["params"].as_object().unwrap().clone();
        let path = format!("{name}/{}{}", strategy.id, row["params"]);
        d.check(&format!("{path}.resolved"), &row["resolved"], &json!(strategy.resolve_params(&params).unwrap()));
        let mut ctx = StrategyCtx::default();
        if let Some(b) = row["benchmark"].as_str() {
            let b = series.get(b);
            ctx.benchmark_close = Some(Arc::new(align(&b.ts, &b.close, &df.ts)));
        }
        let ours = outcome(strategy.run(&df, &params, &ctx).map(|s| {
            let mut out = signals(&s);
            if row["ok"].get("overlays").is_some() {
                out["overlays"] = lines(&s.overlays, true);
                if let Some(o) = &s.oscillator {
                    let hist = o.histogram.as_ref().map(|h| enc_all(h));
                    out["oscillator"] =
                        json!({"name": o.name, "levels": o.levels, "histogram": hist, "lines": lines(&o.lines, false)});
                }
            }
            out
        }));
        let key = if row.get("ok").is_some() { "ok" } else { "error" };
        d.check(&path, &row[key], ours.get(key).unwrap_or(&ours));
    }
    d.finish("strategies");
}

/// Drops what only made sense in Python from a validation message: `[type=..., input_value=...]`
/// and the link to the pydantic documentation (see docs/migration-notes.md).
fn without_pydantic_details(msg: &Value) -> String {
    let lines = msg.as_str().unwrap().lines().filter(|l| !l.starts_with("    For further information visit"));
    lines.map(|l| l.split(" [type=").next().unwrap()).collect::<Vec<_>>().join("\n")
}

#[test]
fn builder_matches_reference() {
    let data = fixture("builder");
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    d.check("catalog", &data[0]["catalog"], &builder::catalog());
    for row in &rows(&data)[1..] {
        let key = row["key"].as_str().unwrap();
        let expected = &row["parsed"];
        match builder::validate(&row["spec"]) {
            Err(Error::Validation { errors, .. }) => {
                let ours: Value = errors.iter().map(|e| json!({"type": e.kind, "loc": e.loc, "msg": e.msg})).collect();
                d.check(&format!("{key}.errors"), &expected["errors"], &ours);
                let text = builder::validate(&row["spec"]).unwrap_err().to_string();
                d.check(&format!("{key}.message"), &json!(without_pydantic_details(&expected["error"])), &json!(text));
                continue;
            }
            Err(e) => panic!("{key}: {e}"),
            Ok(parsed) => d.check(&format!("{key}.parsed"), &expected["ok"], &json!(parsed)),
        }
        let strategy = builder::compile(&row["spec"], "custom:inline").unwrap();
        d.check(&format!("{key}.describe"), &row["describe"], &strategy.describe());
        for run in rows(&row["runs"]) {
            let name = run["series"].as_str().unwrap();
            let ours = outcome(strategy.run(&series.get(name), &Params::new(), &StrategyCtx::default()).map(|s| {
                let mut out = signals(&s);
                out["overlays"] = lines(&s.overlays, true);
                if name != "daily" {
                    for o in out["overlays"].as_array_mut().unwrap() {
                        o.as_object_mut().unwrap().remove("values");
                    }
                }
                out
            }));
            let k = if run.get("ok").is_some() { "ok" } else { "error" };
            d.check(&format!("{key}/{name}"), &run[k], ours.get(k).unwrap_or(&ours));
        }
    }
    d.finish("builder");
}
