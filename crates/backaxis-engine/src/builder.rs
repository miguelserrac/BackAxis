//! No-code Strategy Builder: JSON rule trees evaluated over the candles.
//!
//! ```text
//! Spec    = { name, description, long_entry, long_exit, short_entry, short_exit }  (Group | null)
//! Group   = { type: "group", op: "and" | "or", rules: [Rule | Group, ...] }
//! Rule    = { type: "rule", left: Operand, cmp, right: Operand, right2: Operand | null }
//! Operand = { kind: "price", field } | { kind: "number", value }
//!         | { kind: "indicator", name, params, output }
//! ```

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::error::{Error, FieldError, Result};
use crate::frame::Frame;
use crate::indicators::{self as ind, Rhs};
use crate::num::{py_float, py_repr, py_str};
use crate::strategies::{line, Runner, Signals, Strategy};
use crate::validate::{dict, field, float, list, opt, required, string, text, Field, Model, Object, Ty, NO_LIMIT};

pub const MAX_DEPTH: usize = 4;
pub const MAX_RULES: usize = 48;
const PRICE_FIELDS: [&str; 5] = ["open", "high", "low", "close", "volume"];
const COMPARATORS: [&str; 7] = ["crosses_above", "crosses_below", "gt", "lt", "gte", "lte", "between"];
const RULE_LABEL: &str = "function-after[_between(), Rule]";

struct Entry {
    name: &'static str,
    params: Value,
    outputs: &'static [&'static str],
}

fn entries() -> Vec<Entry> {
    let bands: &[&str] = &["upper", "middle", "lower"];
    let one: &[&str] = &["value"];
    [
        ("sma", json!({"period": 20, "source": "close"}), one),
        ("ema", json!({"period": 20, "source": "close"}), one),
        ("wma", json!({"period": 20, "source": "close"}), one),
        ("rsi", json!({"period": 14}), one),
        ("macd", json!({"fast": 12, "slow": 26, "signal": 9}), &["macd", "signal", "hist"]),
        ("bollinger", json!({"period": 20, "std": 2.0}), bands),
        ("donchian", json!({"period": 20}), bands),
        ("keltner", json!({"period": 20, "mult": 2.0, "atr_period": 10}), bands),
        ("atr", json!({"period": 14}), one),
        ("adx", json!({"period": 14}), &["adx", "plus_di", "minus_di"]),
        ("supertrend", json!({"period": 10, "mult": 3.0}), &["line", "direction"]),
        ("stochastic", json!({"k": 14, "d": 3, "smooth": 3}), &["k", "d"]),
        ("rvol", json!({"period": 20}), one),
    ]
    .into_iter()
    .map(|(name, params, outputs)| Entry { name, params, outputs })
    .collect()
}

fn entry(name: &str) -> Option<Entry> {
    entries().into_iter().find(|e| e.name == name)
}

/// Catalogue of indicators, price fields and comparators offered by the Builder.
pub fn catalog() -> Value {
    let indicators: Map<String, Value> = entries()
        .into_iter()
        .map(|e| (e.name.to_string(), json!({"params": e.params, "outputs": e.outputs})))
        .collect();
    json!({"indicators": indicators, "price_fields": PRICE_FIELDS, "comparators": COMPARATORS})
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Operand {
    kind: String,
    field: Option<String>,
    value: Option<f64>,
    name: Option<String>,
    params: Map<String, Value>,
    output: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Node {
    Rule { left: Box<Operand>, cmp: String, right: Box<Operand>, right2: Option<Box<Operand>> },
    Group { op: String, rules: Vec<Node> },
}

#[derive(Debug, Clone, Deserialize)]
pub struct BuilderSpec {
    pub name: String,
    pub description: String,
    pub long_entry: Option<Node>,
    pub long_exit: Option<Node>,
    pub short_entry: Option<Node>,
    pub short_exit: Option<Node>,
}

fn operand_after(o: &mut Object) -> std::result::Result<(), String> {
    match o["kind"].as_str().unwrap_or("") {
        "price" => {
            let f = o["field"].as_str().filter(|f| !f.is_empty()).unwrap_or("close");
            if !PRICE_FIELDS.contains(&f) {
                return Err(format!("Unknown price field '{f}'"));
            }
        }
        "number" if o["value"].is_null() => return Err("Number operand requires a value".into()),
        "indicator" => {
            let name = py_str(&o["name"]);
            let e = entry(&name).ok_or_else(|| format!("Unknown indicator '{name}'"))?;
            if o["output"].is_null() {
                o["output"] = json!(e.outputs[0]);
            }
            let out = py_str(&o["output"]);
            if !e.outputs.contains(&out.as_str()) {
                return Err(format!("Indicator '{name}' has no output '{out}'"));
            }
            if let Some(k) = o["params"].as_object().and_then(|p| p.keys().find(|k| e.params.get(k.as_str()).is_none()))
            {
                return Err(format!("Indicator '{name}' has no parameter '{k}'"));
            }
        }
        _ => {}
    }
    Ok(())
}

fn operand_model() -> Model {
    Model {
        name: "Operand",
        fields: vec![
            required("kind", Ty::Literal(&["price", "number", "indicator"])),
            field("field", opt(string()), Value::Null),
            field("value", opt(float()), Value::Null),
            field("name", opt(string()), Value::Null),
            field("params", dict(), json!({})),
            field("output", opt(string()), Value::Null),
        ],
        after: Some(operand_after),
    }
}

fn rule_model() -> Model {
    Model {
        name: "Rule",
        fields: vec![
            field("type", Ty::Literal(&["rule"]), json!("rule")),
            required("left", Ty::Model(operand_model)),
            required("cmp", Ty::Literal(&COMPARATORS)),
            required("right", Ty::Model(operand_model)),
            field("right2", opt(Ty::Model(operand_model)), Value::Null),
        ],
        after: Some(|r| {
            if r["cmp"] == "between" && r["right2"].is_null() {
                return Err("'between' requires an upper bound".into());
            }
            Ok(())
        }),
    }
}

fn group_model() -> Model {
    Model {
        name: "Group",
        fields: vec![
            field("type", Ty::Literal(&["group"]), json!("group")),
            field("op", Ty::Literal(&["and", "or"]), json!("and")),
            field("rules", list(Ty::Custom(rule_or_group), 0, NO_LIMIT), json!([])),
        ],
        after: None,
    }
}

/// `Rule | Group`: the first member that accepts the node; otherwise the errors of both.
fn rule_or_group(v: &Value, loc: &mut Vec<Value>, errors: &mut Vec<FieldError>) -> Option<Value> {
    let mut found = Vec::new();
    for (label, model) in [(RULE_LABEL, rule_model()), ("Group", group_model())] {
        loc.push(json!(label));
        let out = model.check(v, loc, &mut found);
        loc.pop();
        if let Some(o) = out {
            return Some(Value::Object(o));
        }
    }
    errors.append(&mut found);
    None
}

fn limits(v: Value) -> std::result::Result<Value, String> {
    fn walk(node: &Value, depth: usize, count: &mut usize) -> std::result::Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(format!("Rule groups can be nested at most {MAX_DEPTH} levels"));
        }
        for r in node["rules"].as_array().into_iter().flatten() {
            if r["type"] == "group" {
                walk(r, depth + 1, count)?;
            } else {
                *count += 1;
            }
        }
        if *count > MAX_RULES {
            return Err(format!("At most {MAX_RULES} rules per block"));
        }
        Ok(())
    }
    if !v.is_null() {
        walk(&v, 1, &mut 0)?;
    }
    Ok(v)
}

pub fn spec_model() -> Model {
    let block = |name| -> Field { field(name, opt(Ty::Model(group_model)), Value::Null).after(limits) };
    Model {
        name: "BuilderSpec",
        fields: vec![
            field("name", text(1, 120), json!("Custom strategy")),
            field("description", text(0, 1000), json!("")),
            block("long_entry"),
            block("long_exit"),
            block("short_entry"),
            block("short_exit"),
        ],
        after: Some(|s| {
            let nonempty = |k: &str| s[k]["rules"].as_array().is_some_and(|r| !r.is_empty());
            if nonempty("long_entry") || nonempty("short_entry") {
                Ok(())
            } else {
                Err("Define at least one long or short entry rule".into())
            }
        }),
    }
}

/// Validates a spec and returns it normalized (`model_dump`).
pub fn validate(spec: &Value) -> Result<Object> {
    spec_model().validate(spec)
}

pub fn compile(spec: &Value, id: &str) -> Result<Strategy> {
    let parsed: BuilderSpec =
        serde_json::from_value(Value::Object(validate(spec)?)).map_err(|e| Error::Internal(e.to_string()))?;
    Ok(Strategy {
        id: id.to_string(),
        name: parsed.name.clone(),
        category: "Custom".into(),
        description: parsed.description.clone(),
        params: vec![],
        needs_benchmark: false,
        source: "custom",
        runner: Runner::Builder(Arc::new(parsed)),
    })
}

type Key = Vec<(String, Value)>;

struct Cached {
    name: String,
    params: Key,
    output: &'static str,
    series: Arc<Vec<f64>>,
}

struct Evaluator<'a> {
    df: &'a Frame,
    cache: Vec<Cached>,
}

/// Equality of Python dictionary keys: `10`, `10.0` and `True` / `1` are the same value.
fn same_value(a: &Value, b: &Value) -> bool {
    let n = |v: &Value| v.as_f64().or_else(|| v.as_bool().map(|b| f64::from(u8::from(b))));
    match (n(a), n(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

enum Data {
    Series(Arc<Vec<f64>>),
    Level(f64),
}

impl Data {
    fn rhs(&self) -> Rhs<'_> {
        match self {
            Data::Series(s) => Rhs::Series(s),
            Data::Level(v) => Rhs::Level(*v),
        }
    }
}

/// Smoothing that a period belongs to; each one has its own valid range.
pub(crate) enum Smoothing {
    Rolling,
    Span,
    Wilder,
}

fn window(p: &Object, key: &str, kind: Smoothing) -> Result<usize> {
    period(p.get(key).unwrap_or(&Value::Null), kind)
}

pub(crate) fn period(v: &Value, kind: Smoothing) -> Result<usize> {
    let x = py_float(v)?;
    if x.is_nan() {
        return Err(Error::value("cannot convert float NaN to integer"));
    }
    let n = x.round_ties_even() as i64;
    match kind {
        Smoothing::Rolling if n < 0 => Err(Error::value("window must be an integer 0 or greater")),
        Smoothing::Span if n < 1 => Err(Error::value("span must satisfy: span >= 1")),
        Smoothing::Wilder if n == 0 => Err(Error::Internal("division by zero".into())),
        Smoothing::Wilder if n < 0 => Err(Error::value("alpha must satisfy: 0 < alpha <= 1")),
        _ => Ok(n as usize),
    }
}

impl Evaluator<'_> {
    fn indicator(&mut self, name: &str, params: &Object, output: &str) -> Result<Arc<Vec<f64>>> {
        let e = entry(name).ok_or_else(|| Error::Value(format!("Unknown indicator '{name}'")))?;
        let mut p = e.params.as_object().cloned().unwrap_or_default();
        for (k, v) in params {
            p.insert(k.clone(), v.clone());
        }
        let mut key: Key = p.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        key.sort_by(|a, b| a.0.cmp(&b.0));
        let same = |c: &&Cached| {
            c.name == name && c.params.iter().zip(&key).all(|(a, b)| a.0 == b.0 && same_value(&a.1, &b.1))
        };
        if let Some(c) = self.cache.iter().filter(same).find(|c| c.output == output) {
            return Ok(c.series.clone());
        }
        use Smoothing::{Rolling, Span, Wilder};
        let (h, l, c) = (&self.df.high, &self.df.low, &self.df.close);
        let src = match p.get("source") {
            Some(s) => self.df.field(&py_str(s)).ok_or_else(|| Error::Internal(py_repr(s)))?,
            None => c,
        };
        let out: Vec<(&'static str, Vec<f64>)> = match name {
            "sma" => vec![("value", ind::sma(src, window(&p, "period", Rolling)?))],
            "ema" => vec![("value", ind::ema(src, window(&p, "period", Span)?))],
            "wma" => vec![("value", ind::wma(src, window(&p, "period", Rolling)?))],
            "rsi" => vec![("value", ind::rsi(c, window(&p, "period", Wilder)?))],
            "macd" => {
                let [m, s, hist] =
                    ind::macd(c, window(&p, "fast", Span)?, window(&p, "slow", Span)?, window(&p, "signal", Span)?);
                vec![("macd", m), ("signal", s), ("hist", hist)]
            }
            "bollinger" => {
                let [lo, mid, up] = ind::bollinger(c, window(&p, "period", Rolling)?, py_float(&p["std"])?);
                vec![("upper", up), ("middle", mid), ("lower", lo)]
            }
            "donchian" => {
                let [up, lo] = ind::donchian(h, l, window(&p, "period", Rolling)?);
                let mid = up.iter().zip(&lo).map(|(a, b)| (a + b) / 2.0).collect();
                vec![("upper", up), ("lower", lo), ("middle", mid)]
            }
            "keltner" => {
                let (n, mult) = (window(&p, "period", Span)?, py_float(&p["mult"])?);
                let [lo, mid, up] = ind::keltner(h, l, c, n, mult, window(&p, "atr_period", Wilder)?);
                vec![("upper", up), ("middle", mid), ("lower", lo)]
            }
            "atr" => vec![("value", ind::atr(h, l, c, window(&p, "period", Wilder)?))],
            "adx" => {
                let [a, pdi, mdi] = ind::adx(h, l, c, window(&p, "period", Wilder)?);
                vec![("adx", a), ("plus_di", pdi), ("minus_di", mdi)]
            }
            "supertrend" => {
                let [ln, d] = ind::supertrend(h, l, c, window(&p, "period", Wilder)?, py_float(&p["mult"])?);
                vec![("line", ln), ("direction", d)]
            }
            "stochastic" => {
                let (k, d) = (window(&p, "k", Rolling)?, window(&p, "d", Rolling)?);
                let [k, d] = ind::stochastic(h, l, c, k, d, window(&p, "smooth", Rolling)?);
                vec![("k", k), ("d", d)]
            }
            _ => vec![("value", ind::relative_volume(&self.df.volume, window(&p, "period", Rolling)?))],
        };
        let mut found = None;
        for (o, series) in out {
            let series = Arc::new(series);
            if o == output {
                found = Some(series.clone());
            }
            self.cache.push(Cached { name: name.to_string(), params: key.clone(), output: o, series });
        }
        found.ok_or_else(|| Error::Value(format!("Indicator '{name}' has no output '{output}'")))
    }

    fn operand(&mut self, op: &Operand) -> Result<Data> {
        Ok(match op.kind.as_str() {
            "number" => Data::Level(op.value.unwrap_or(f64::NAN)),
            "price" => {
                let f = op.field.as_deref().filter(|f| !f.is_empty()).unwrap_or("close");
                Data::Series(Arc::new(self.df.field(f).unwrap_or(&self.df.close).to_vec()))
            }
            _ => Data::Series(self.indicator(
                op.name.as_deref().unwrap_or(""),
                &op.params,
                op.output.as_deref().unwrap_or(""),
            )?),
        })
    }

    fn eval(&mut self, node: &Node) -> Result<Vec<bool>> {
        let n = self.df.len();
        match node {
            Node::Group { op, rules } => {
                let mut acc: Option<Vec<bool>> = None;
                for r in rules {
                    let part = self.eval(r)?;
                    acc = Some(match acc {
                        None => part,
                        Some(a) if op == "and" => a.iter().zip(&part).map(|(x, y)| *x && *y).collect(),
                        Some(a) => a.iter().zip(&part).map(|(x, y)| *x || *y).collect(),
                    });
                }
                Ok(acc.unwrap_or_else(|| vec![false; n]))
            }
            Node::Rule { left, cmp, right, right2 } => {
                let (a, b) = (self.operand(left)?, self.operand(right)?);
                let a = match a {
                    Data::Series(s) => s,
                    Data::Level(v) => Arc::new(vec![v; n]),
                };
                let b = b.rhs();
                let each = |f: &dyn Fn(f64, f64) -> bool| -> Vec<bool> { (0..n).map(|i| f(a[i], b.at(i))).collect() };
                Ok(match cmp.as_str() {
                    "crosses_above" => ind::cross_above(&a, b),
                    "crosses_below" => ind::cross_below(&a, b),
                    "gt" => each(&|x, y| x > y),
                    "lt" => each(&|x, y| x < y),
                    "gte" => each(&|x, y| x >= y),
                    "lte" => each(&|x, y| x <= y),
                    _ => {
                        let top = match right2 {
                            Some(o) => self.operand(o)?,
                            None => Data::Level(f64::NAN),
                        };
                        let top = top.rhs();
                        (0..n).map(|i| a[i] >= b.at(i) && a[i] <= top.at(i)).collect()
                    }
                })
            }
        }
    }

    fn block(&mut self, node: Option<&Node>) -> Result<Vec<bool>> {
        node.map_or_else(|| Ok(vec![false; self.df.len()]), |g| self.eval(g))
    }
}

impl BuilderSpec {
    pub fn signals(&self, df: &Frame) -> Result<Signals> {
        let mut ev = Evaluator { df, cache: vec![] };
        let entries = ev.block(self.long_entry.as_ref())?;
        let exits = ev.block(self.long_exit.as_ref())?;
        let has_short = matches!(&self.short_entry, Some(Node::Group { rules, .. }) if !rules.is_empty());
        let (short_entries, short_exits) = if has_short {
            (ev.block(self.short_entry.as_ref())?, ev.block(self.short_exit.as_ref())?)
        } else {
            (vec![false; df.len()], vec![false; df.len()])
        };
        let mut overlays = Vec::new();
        for c in &ev.cache {
            let on_price =
                matches!(c.name.as_str(), "sma" | "ema" | "wma" | "bollinger" | "donchian" | "keltner" | "supertrend");
            if !on_price || c.output == "direction" || overlays.len() >= 6 {
                continue;
            }
            let values: Vec<String> = c.params.iter().filter(|(k, _)| k != "source").map(|(_, v)| py_str(v)).collect();
            let mut label = format!("{} {}", c.name.to_uppercase(), values.join(" "));
            if !matches!(c.output, "value" | "line") {
                label += &format!(" {}", c.output);
            }
            let color = if overlays.len() % 2 == 0 { "ind1" } else { "ind2" };
            overlays.push(line(label, c.series.to_vec(), color, "solid"));
        }
        Ok(Signals {
            entries,
            exits,
            short_entries: Some(short_entries),
            short_exits: Some(short_exits),
            overlays,
            oscillator: None,
        })
    }
}
