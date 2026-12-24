//! Service-level fixtures: complete requests and their payloads, logs included.

use backaxis_engine::context::{Context, Lang};
use backaxis_engine::host::Host;
use backaxis_engine::schemas::*;
use backaxis_engine::{backtest, calendar, montecarlo, optimizer, portfolio, scanner, walkforward};
use backaxis_engine::{Error, Result};
use regex::Regex;
use serde_json::{json, Value};

use crate::common::{fixture, rows, Diff};

/// Hides wall-clock values, exactly as the reference exporter does.
pub struct Stable(Vec<(Regex, &'static str)>);

impl Stable {
    pub fn new() -> Self {
        let rx = |p: &str| Regex::new(p).unwrap();
        Stable(vec![
            (rx(r"(data|datos) [\d.,]+ ms · (engine|motor) [\d.,]+ ms"), "$1 <T> ms · $2 <T> ms"),
            (rx(r"[\d.,]+ ?s \("), "<T>s ("),
            (rx(r"(folds in|ventanas en) [\d.,]+ ?s"), "$1 <T>s"),
            (rx(r"(errors|errores) · [\d.,]+ ?s$"), "$1 · <T>s"),
        ])
    }

    fn mask(&self, msg: &str) -> String {
        self.0.iter().fold(msg.to_string(), |m, (rx, to)| rx.replace_all(&m, *to).into_owned())
    }

    pub fn apply(&self, v: Value) -> Value {
        match v {
            Value::Object(m) => {
                let volatile = ["elapsed_ms", "timing_ms", "scanned_at", "run_ref", "run_id", "uptime_s", "elapsed_s"];
                let keep = m.into_iter().filter(|(k, _)| !volatile.contains(&k.as_str()));
                keep.map(|(k, v)| {
                    let v = match v {
                        Value::Array(log) if k == "log" => log
                            .iter()
                            .map(|e| json!({"level": e["level"], "msg": self.mask(e["msg"].as_str().unwrap())}))
                            .collect(),
                        // The only value that depends on the release.
                        _ if k == "app_version" => json!("<version>"),
                        v => self.apply(v),
                    };
                    (k, v)
                })
                .collect()
            }
            Value::Array(a) => a.into_iter().map(|x| self.apply(x)).collect(),
            // NaN cannot travel in JSON: the payload carries a null.
            Value::String(s) if s == "nan" => Value::Null,
            v => v,
        }
    }
}

fn drop_logs(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("log");
            m.remove("data_status");
            m.values_mut().for_each(drop_logs);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_logs),
        _ => {}
    }
}

/// The runs of a comparison load in parallel, and the first one to ask for a symbol is the one that
/// logs its download. Their lines are compared together.
fn pool_logs(answer: &mut Value) {
    let Some(runs) = answer.pointer_mut("/ok/runs").and_then(Value::as_array_mut) else { return };
    let mut lines: Vec<Value> =
        runs.iter_mut().filter_map(|r| r.get_mut("log")?.as_array_mut()).flat_map(std::mem::take).collect();
    lines.sort_by_key(Value::to_string);
    answer["ok"]["log"] = lines.into();
}

fn run_one(part: &str, host: &dyn Host, row: &Value) -> Result<Value> {
    let req = &row["request"];
    match part {
        "backtest" => backtest::run_backtest(host, &BacktestRequest::parse(req)?),
        "compare" => Ok(backtest::run_compare(host, &CompareRequest::parse(req)?)),
        "optimize" => optimizer::run_optimization(host, &OptimizeRequest::parse(req)?, Some(1)),
        "walkforward" => walkforward::walk_forward(host, &WalkForwardRequest::parse(req)?, Some(1)),
        "montecarlo" => montecarlo::monte_carlo(host, &MonteCarloRequest::parse(req)?),
        "portfolio" => portfolio::run_portfolio(host, &PortfolioRequest::parse(req)?),
        "scanner" => {
            let now = calendar::parse_iso(row["now"].as_str().unwrap()).unwrap();
            scanner::run_scan(host, &ScanRequest::parse(req)?, None, now)
        }
        other => panic!("unknown part {other}"),
    }
}

/// Runs every request of a fixture on a fresh host. Without `logs`, log lines and data sources,
/// which depend on the cache of the host, are left out.
pub fn check(part: &str, new_host: impl Fn() -> Box<dyn Host>, logs: bool) {
    let stable = Stable::new();
    let data = fixture(part);
    let runs = rows(data.get("runs").unwrap_or(&data));
    let mut d = Diff::default();
    for row in runs {
        let lang = if row["lang"] == "es" { Lang::Es } else { Lang::En };
        let ctx = Context { lang, ..Context::default() };
        let host = new_host();
        let ours = ctx.enter(|| match run_one(part, host.as_ref(), row) {
            Ok(v) => json!({"ok": v}),
            Err(e @ Error::Validation { .. }) => panic!("{part}/{}: {e}", row["key"]),
            Err(e) => json!({"error": e.to_string()}),
        });
        let mut ours = stable.apply(ours);
        let mut expected = json!({});
        for k in ["ok", "error"] {
            if let Some(v) = row.get(k) {
                expected[k] = stable.apply(v.clone());
            }
        }
        // Some rows keep only part of the payload (see the exporter).
        if let (Some(e), Some(o)) = (expected["ok"].as_object(), ours.get_mut("ok").and_then(Value::as_object_mut)) {
            if part == "backtest" {
                o.retain(|k, _| e.contains_key(k));
            }
            if part == "portfolio" {
                let text = |x: &Value| [&x["msg"], &x["level"]].map(|v| v.as_str().unwrap().to_string());
                o["log"].as_array_mut().unwrap().sort_by_key(text);
            }
        }
        if part == "compare" {
            pool_logs(&mut ours);
            pool_logs(&mut expected);
        }
        if !logs {
            drop_logs(&mut ours);
            drop_logs(&mut expected);
        }
        let expected =
            expected.as_object().unwrap().iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone()));
        let key = row["key"].as_str().unwrap_or("scan").to_string();
        d.check(&format!("{key}[{}]", row["lang"].as_str().unwrap_or("en")), &expected.collect(), &ours);
    }
    eprintln!("{part}: {} requests", runs.len());
    d.finish(part);
}
