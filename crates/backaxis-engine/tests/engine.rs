//! Both simulators and the metrics of every simulation against the reference.

mod common;

use backaxis_engine::engine::{simulate, EngineConfig, SignalSet, Simulation, SubBarResolver, Trade};
use backaxis_engine::metrics;
use common::*;
use serde_json::{json, Value};

fn trade_row(t: &Trade, fields: &[Value]) -> Value {
    let opt = |x: Option<f64>| x.map_or(Value::Null, enc);
    fields
        .iter()
        .map(|f| match f.as_str().unwrap() {
            "id" => json!(t.id),
            "entry_index" => json!(t.entry_index),
            "exit_index" => json!(t.exit_index),
            "signal_index" => json!(t.signal_index),
            "entry_price" => enc(t.entry_price),
            "exit_price" => enc(t.exit_price),
            "shares" => enc(t.shares),
            "entry_fee" => enc(t.entry_fee),
            "exit_fee" => enc(t.exit_fee),
            "pnl" => enc(t.pnl),
            "return_pct" => enc(t.return_pct),
            "bars_held" => json!(t.bars_held),
            "exit_reason" => json!(t.exit_reason),
            "direction" => json!(t.direction),
            "mae" => enc(t.mae),
            "mfe" => enc(t.mfe),
            "r_multiple" => opt(t.r_multiple),
            "financing" => enc(t.financing),
            "partial_exits" => json!(t.partial_exits),
            "initial_stop" => opt(t.initial_stop),
            "initial_target" => opt(t.initial_target),
            "equity_at_entry" => enc(t.equity_at_entry),
            other => panic!("unknown field {other}"),
        })
        .collect()
}

fn record(ts: &[i64], sim: &Simulation, fields: &[Value], full: bool, initial: f64) -> Value {
    let sampled = |v: &[f64]| -> Value { v.iter().step_by(if full { 1 } else { 9 }).map(|x| enc(*x)).collect() };
    let trades: Vec<&Trade> = sim.trades.iter().collect();
    let m = metrics::compute(&metrics::Input {
        ts,
        equity: &sim.equity,
        benchmark: &sim.benchmark,
        trades: &trades,
        initial_capital: initial,
        position: Some(&sim.position),
        ppy: Some(252.0),
    });
    let ib = &sim.intrabar;
    json!({
        "trades": sim.trades.iter().map(|t| trade_row(t, fields)).collect::<Vec<_>>(),
        "equity": sampled(&sim.equity),
        "position": sampled(&sim.position),
        "final": sim.equity.last().map(|x| enc(*x)),
        "events": sim.events,
        "intrabar": {
            "policy": ib.policy.name(), "ambiguous": ib.ambiguous, "resolved": ib.resolved,
            "unresolved": ib.unresolved, "stop_first": ib.stop_first, "target_first": ib.target_first,
        },
        "metrics": m,
    })
}

fn run_file(name: &str) {
    let data = fixture(name);
    let fields = rows(&data["trade_fields"]);
    let mut series = SeriesCache::default();
    let sub = series.get("sub_hourly");
    let mut d = Diff::default();
    let mut trades = 0;
    for case in rows(&data["cases"]) {
        let label = format!("{}/{}", case["label"].as_str().unwrap(), case["series"].as_str().unwrap());
        let df = series.get(case["series"].as_str().unwrap());
        let cfg: EngineConfig = serde_json::from_value(case["config"].clone()).expect("engine config");
        let sig = &data["signals"][case["signals"].as_str().unwrap()];
        let n = df.len();
        let side = |ok: bool, key: &str| if ok { flags(n, &sig[key]) } else { vec![false; n] };
        let (long, short) = (cfg.direction.long(), cfg.direction.short());
        let (le, lx) = (side(long, "entries"), side(long, "exits"));
        let (se, sx) = (side(short, "short_entries"), side(short, "short_exits"));
        let set = SignalSet {
            entries: &le,
            exits: &lx,
            short_entries: short.then_some(&se[..]),
            short_exits: short.then_some(&sx[..]),
        };
        let resolver = (case["resolver"] == true).then(|| SubBarResolver::new(&sub, 86_400));
        for (kind, expected) in case["out"].as_object().unwrap() {
            let sim = simulate(&df, set, &cfg, kind == "events", resolver.as_ref());
            trades += sim.trades.len();
            let ours = record(&df.ts, &sim, fields, case["full"] == true, cfg.initial_capital);
            d.check(&format!("{label}/{kind}"), &expected["ok"], &ours);
        }
    }
    eprintln!("{name}: {trades} trades");
    d.finish(name);
}

#[test]
fn every_feature_matches_reference() {
    run_file("engine_cases");
}

#[test]
fn random_feature_mixes_match_reference() {
    run_file("engine_random");
}
