//! numpy primitives, analytics, asset profiles, data quality, hashes and chart studies.

mod common;

use backaxis_engine::analytics;
use backaxis_engine::assets;
use backaxis_engine::engine::{simulate, Direction, EngineConfig, SignalSet};
use backaxis_engine::frame::Frame;
use backaxis_engine::metrics;
use backaxis_engine::num;
use backaxis_engine::quality;
use backaxis_engine::repro::data_hash;
use backaxis_engine::sample;
use backaxis_engine::strategies::{self, StrategyCtx};
use backaxis_engine::studies;
use common::*;
use serde_json::{json, Map, Value};

#[test]
fn array_functions_match_numpy() {
    let data = fixture("numeric");
    let mut d = Diff::default();
    for (n, a) in data["arrays"].as_object().unwrap() {
        let v = floats(&a["values"]);
        let mut check = |k: &str, ours: Value| d.check(&format!("{n}.{k}"), &a[k], &ours);
        check("percentile", floats(&a["q"]).iter().map(|q| json!(num::percentile(&v, *q))).collect());
        check("sum", json!(num::sum(&v)));
        check("mean", json!(num::mean(&v)));
        check("std0", json!(num::std(&v, 0)));
        check("std1", if v.len() > 1 { json!(num::std(&v, 1)) } else { Value::Null });
        check("median", json!(num::median(&v)));
        let (hist, edges) = num::histogram(&v, 30);
        check("hist", json!(hist));
        check("edges", json!(edges));
    }
    let c = &data["constant_hist"];
    let (hist, edges) = num::histogram(&floats(&c["values"]), 30);
    d.check("constant.hist", &c["hist"], &json!(hist));
    d.check("constant.edges", &c["edges"], &json!(edges));
    for r in rows(&data["round"]) {
        let (x, digits) = (dec(&r["x"]), r["d"].as_u64().unwrap());
        assert_eq!(num::np_round(x, digits as i32), dec(&r["np"]), "np.round({x}, {digits})");
        assert_eq!(num::py_round(x, digits as usize), dec(&r["py"]), "round({x}, {digits})");
    }
    d.finish("arrays");
}

#[test]
fn metrics_of_synthetic_curves_match() {
    let mut d = Diff::default();
    for r in rows(&fixture("analytics")["metrics"]) {
        let equity = floats(&r["equity"]);
        let ts: Vec<i64> = (0..equity.len() as i64).map(|i| 1_577_836_800 + i * 86_400).collect();
        let m = metrics::compute(&metrics::Input {
            ts: &ts,
            equity: &equity,
            benchmark: &floats(&r["benchmark"]),
            trades: &[],
            initial_capital: dec(&r["initial"]),
            position: None,
            ppy: r["ppy"].as_f64(),
        });
        d.check(&format!("{}/{}", r["label"], r["ppy"]), &r["ok"], &json!(m));
    }
    d.finish("metrics");
}

/// NaN cannot travel in JSON: where the reference has one, the payload carries a null.
fn null_nan(v: &Value) -> Value {
    match v {
        Value::String(s) if s == "nan" => Value::Null,
        Value::Array(a) => a.iter().map(null_nan).collect(),
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), null_nan(v))).collect::<Map<_, _>>().into(),
        v => v.clone(),
    }
}

#[test]
fn analytics_match() {
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    for r in rows(&fixture("analytics")["analytics"]) {
        let name = r["series"].as_str().unwrap();
        let df = series.get(name);
        let other = series.get("daily1");
        let strategy = strategies::find(r["strategy"].as_str().unwrap()).unwrap();
        let sig = strategy.run(&df, r["params"].as_object().unwrap(), &StrategyCtx::default()).unwrap();
        let cfg = EngineConfig { direction: Direction::Both, stop_loss: Some(0.03), ..EngineConfig::default() };
        let set = SignalSet {
            entries: &sig.entries,
            exits: &sig.exits,
            short_entries: sig.short_entries.as_deref(),
            short_exits: sig.short_exits.as_deref(),
        };
        let sim = simulate(&df, set, &cfg, false, None);
        let ppy = dec(&r["ppy"]);
        let trades: Vec<_> = sim.trades.iter().collect();
        // The reference matches timestamps exactly here; the analytics forward-fill the gaps.
        let bench: Vec<f64> =
            df.ts.iter().map(|t| other.ts.binary_search(t).map_or(f64::NAN, |i| other.close[i])).collect();
        let rolling = |b: &[f64], n: usize| analytics::rolling(&sim.equity, b, n, ppy);
        let mut splits = Map::new();
        for key in r["ok"]["splits"].as_object().unwrap().keys() {
            let parts: Vec<&str> = key.split('|').collect();
            let date = Some(parts[2]).filter(|p| *p != "None");
            let cut = analytics::split_index(&df.ts, parts[0], parts[1].parse().unwrap(), date).unwrap();
            let out = cut.map(|c| analytics::split_metrics(&df.ts, &sim, c, 10_000.0, ppy).to_json());
            splits.insert(key.clone(), out.unwrap_or(Value::Null));
        }
        let ours = json!({
            "metrics": metrics::compute(&metrics::Input {
                ts: &df.ts, equity: &sim.equity, benchmark: &sim.benchmark, trades: &trades,
                initial_capital: 10_000.0, position: Some(&sim.position), ppy: Some(ppy),
            }),
            "monthly": analytics::monthly_returns(&df.ts, &sim.equity),
            "breakdowns": analytics::breakdowns(&sim.trades, &df, true),
            "rolling": {"20": rolling(&df.close, 20), "63": rolling(&df.close, 63)},
            "rolling_other": rolling(&bench, 20),
            "splits": splits,
        });
        d.check(&format!("{name}/{ppy}"), &null_nan(r.get("ok").unwrap_or(r)), &ours);
    }
    d.finish("analytics");
}

#[test]
fn asset_profiles_match() {
    let data = fixture("analytics");
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    for r in rows(&data["assets"]) {
        let symbol = r["symbol"].as_str().unwrap();
        let ours = json!(assets::profile(symbol, r["price"].as_f64()));
        d.check(&format!("{symbol}/{}", r["price"]), &r["profile"], &ours);
    }
    for r in rows(&data["ppy"]) {
        let ts = series.get(r["series"].as_str().unwrap()).ts;
        for (days, x) in r["auto"].as_object().unwrap() {
            let ours = json!(assets::periods_per_year(&ts, days.parse().unwrap()));
            d.check(&format!("{}.{days}", r["series"]), x, &ours);
        }
        d.check(&format!("{}.observed", r["series"]), &r["observed"], &json!(metrics::periods_per_year(&ts)));
    }
    d.finish("assets");
}

#[test]
fn quality_reports_match() {
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    for r in rows(&fixture("analytics")["quality"]) {
        let name = r["name"].as_str().unwrap();
        let df = match r.get("frame") {
            Some(f) => frame(f),
            None if name == "empty" => Frame::default(),
            None => series.get(name),
        };
        for (i, q) in rows(&r["reports"]).iter().enumerate() {
            let ours = quality::inspect_with(&df, q["timeframe"].as_str(), q["asset_class"].as_str(), dec(&q["sigma"]));
            d.check(&format!("{name}[{i}]"), &q["report"], &ours);
        }
    }
    d.finish("quality");
}

#[test]
fn data_hashes_are_identical() {
    let data = fixture("analytics");
    let mut series = SeriesCache::default();
    let mut checked = 0;
    for r in rows(&data["hash"]) {
        let df = match r["series"].as_str() {
            None => frame(&data["hash_frame"]),
            Some("") => Frame::default(),
            Some(s) if s.starts_with("DEMO:") => sample::load(s).unwrap(),
            Some(s) => series.get(s),
        };
        let symbol = r["symbol"].as_str().unwrap();
        let ours = data_hash(&df, symbol, r["timeframe"].as_str().unwrap(), r["adjustment"].as_str());
        assert_eq!(ours, r["hash"].as_str().unwrap(), "{} {symbol}", r["series"]);
        checked += 1;
    }
    assert!(checked >= 50, "only {checked} hashes checked");
}

#[test]
fn chart_studies_match() {
    let mut series = SeriesCache::default();
    let mut d = Diff::default();
    for r in rows(&fixture("analytics")["studies"]) {
        let items: Vec<studies::Item> = rows(&r["items"])
            .iter()
            .map(|i| studies::Item {
                kind: i["type"].as_str().unwrap().into(),
                params: i["params"].as_object().unwrap().clone(),
            })
            .collect();
        let name = r["series"].as_str().unwrap();
        d.check(name, &r["out"], &studies::compute(&series.get(name), &items).unwrap());
    }
    d.finish("studies");
}
