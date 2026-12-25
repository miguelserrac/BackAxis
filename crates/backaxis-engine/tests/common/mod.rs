//! Fixture loading and comparison. The fixtures hold the outputs of the Python engine that this
//! crate replaces (see `tests/fixtures/README.md`).
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;

use backaxis_engine::frame::Frame;
use backaxis_engine::Error;
use serde_json::{json, Value};

/// Acceptance criterion of the port.
pub const REL_TOL: f64 = 1e-9;

/// When the fixtures were recorded: 2026-12-24 18:30 UTC. Requests without an end date reach it.
pub const RECORDED_AT: i64 = 1_798_137_000;

pub fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/{name}.json.gz"));
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut text = String::new();
    flate2::read::GzDecoder::new(file).read_to_string(&mut text).expect("valid gzip");
    serde_json::from_str(&text).expect("valid JSON")
}

pub fn rows(v: &Value) -> &Vec<Value> {
    v.as_array().expect("array")
}

/// Decodes a number; "nan", "inf" and "-inf" stand for the non-finite ones.
pub fn dec(v: &Value) -> f64 {
    match v {
        Value::String(s) => match s.as_str() {
            "nan" => f64::NAN,
            "-0" => -0.0,
            "inf" => f64::INFINITY,
            "-inf" => f64::NEG_INFINITY,
            other => panic!("not a number: {other}"),
        },
        v => v.as_f64().unwrap_or_else(|| panic!("not a number: {v}")),
    }
}

pub fn floats(v: &Value) -> Vec<f64> {
    rows(v).iter().map(dec).collect()
}

pub fn enc(x: f64) -> Value {
    if x.is_nan() {
        json!("nan")
    } else if x.is_infinite() {
        json!(if x > 0.0 { "inf" } else { "-inf" })
    } else {
        json!(x)
    }
}

pub fn enc_all(v: &[f64]) -> Value {
    v.iter().map(|x| enc(*x)).collect()
}

/// Positions of the set flags.
pub fn on(flags: &[bool]) -> Value {
    flags.iter().enumerate().filter(|(_, x)| **x).map(|(i, _)| json!(i)).collect()
}

pub fn flags(n: usize, idx: &Value) -> Vec<bool> {
    let mut out = vec![false; n];
    for i in rows(idx) {
        out[i.as_u64().expect("index") as usize] = true;
    }
    out
}

pub fn frame(v: &Value) -> Frame {
    Frame {
        ts: rows(&v["t"]).iter().map(|t| t.as_i64().expect("timestamp")).collect(),
        open: floats(&v["o"]),
        high: floats(&v["h"]),
        low: floats(&v["l"]),
        close: floats(&v["c"]),
        volume: floats(&v["v"]),
    }
}

#[derive(Default)]
pub struct SeriesCache(HashMap<String, Frame>);

impl SeriesCache {
    pub fn get(&mut self, name: &str) -> Frame {
        self.0.entry(name.to_string()).or_insert_with(|| frame(&fixture(&format!("series/{name}")))).clone()
    }
}

/// `{"ok": ...}` or `{"error": message}`, as in the fixtures.
pub fn outcome(r: Result<Value, Error>) -> Value {
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Differences between a reference value and ours.
#[derive(Default)]
pub struct Diff {
    pub errors: Vec<String>,
    pub total: usize,
    pub worst: f64,
}

impl Diff {
    fn fail(&mut self, path: &str, expected: &Value, actual: &Value) {
        self.total += 1;
        if self.errors.len() < 40 {
            let short = |v: &Value| v.to_string().chars().take(160).collect::<String>();
            self.errors.push(format!("{path}: expected {} got {}", short(expected), short(actual)));
        }
    }

    /// Numbers must agree within [`REL_TOL`]; everything else must be identical.
    pub fn check(&mut self, path: &str, expected: &Value, actual: &Value) {
        match (expected, actual) {
            (Value::Number(a), Value::Number(b)) => {
                let (x, y) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
                if x == y {
                    return;
                }
                let rel = (x - y).abs() / x.abs().max(y.abs());
                if rel > REL_TOL {
                    self.fail(path, expected, actual);
                } else {
                    self.worst = self.worst.max(rel);
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    self.fail(&format!("{path}.len"), &json!(a.len()), &json!(b.len()));
                    return;
                }
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    self.check(&format!("{path}[{i}]"), x, y);
                }
            }
            (Value::Object(a), Value::Object(b)) => {
                for (k, x) in a {
                    match b.get(k) {
                        Some(y) => self.check(&format!("{path}.{k}"), x, y),
                        None => self.fail(&format!("{path}.{k}"), x, &json!("<missing>")),
                    }
                }
                // The Python engine had no tolerant fingerprint: here it must exist, and its own
                // tests check it.
                let data = path.ends_with(".reproducibility.data");
                if data && !b.get("tolerant").is_some_and(|t| t["shape"].is_string() && t["level"].is_array()) {
                    self.fail(&format!("{path}.tolerant"), &json!("<a fingerprint>"), actual);
                }
                for k in b.keys().filter(|k| !a.contains_key(*k) && !(data && *k == "tolerant")) {
                    self.fail(&format!("{path}.{k}"), &json!("<missing>"), &b[k]);
                }
            }
            (a, b) if a == b => {}
            _ => self.fail(path, expected, actual),
        }
    }

    pub fn finish(self, label: &str) {
        eprintln!("{label}: largest relative error {:.1e}", self.worst);
        assert!(self.total == 0, "{label}: {} differences\n{}", self.total, self.errors.join("\n"));
    }
}
