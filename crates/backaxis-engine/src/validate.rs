//! Declarative request validation with the coercions, defaults, limits and error messages of
//! the pydantic models that define the public API.
//!
//! [`Model::validate`] returns the normalized object (every field present, in declaration
//! order), which is what the API echoes back as `request`.

use serde_json::{json, Map, Value};

use crate::error::{Error, FieldError};
use crate::num::{fmt_g, parse_py_float};

pub type Object = Map<String, Value>;

/// Inclusive (`ge`, `le`) and exclusive (`gt`, `lt`) limits of a number.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bounds {
    pub gt: Option<f64>,
    pub ge: Option<f64>,
    pub lt: Option<f64>,
    pub le: Option<f64>,
}

pub type CustomFn = fn(&Value, &mut Vec<Value>, &mut Vec<FieldError>) -> Option<Value>;

#[derive(Clone)]
pub enum Ty {
    Any,
    Bool,
    Str {
        min: usize,
        max: usize,
    },
    /// A string accepted by the function; the text is the pattern quoted in the error.
    Pattern(&'static str, fn(&str) -> bool),
    Float(Bounds),
    Int(Bounds),
    Literal(&'static [&'static str]),
    IntLiteral(&'static [i64]),
    List {
        item: Box<Ty>,
        min: usize,
        max: usize,
    },
    Dict(Box<Ty>),
    Model(fn() -> Model),
    Optional(Box<Ty>),
    Custom(CustomFn),
}

type FieldAfter = fn(Value) -> Result<Value, String>;
type ModelAfter = fn(&mut Object) -> Result<(), String>;

#[derive(Clone)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
    /// `None` marks a required field.
    pub default: Option<Value>,
    pub after: Option<FieldAfter>,
}

#[derive(Clone)]
pub struct Model {
    pub name: &'static str,
    pub fields: Vec<Field>,
    pub after: Option<ModelAfter>,
}

pub const NO_LIMIT: usize = usize::MAX;

pub fn string() -> Ty {
    Ty::Str { min: 0, max: NO_LIMIT }
}

pub fn text(min: usize, max: usize) -> Ty {
    Ty::Str { min, max }
}

pub fn float() -> Ty {
    Ty::Float(Bounds::default())
}

pub fn between(ge: f64, le: f64) -> Bounds {
    Bounds { ge: Some(ge), le: Some(le), ..Bounds::default() }
}

pub fn above(gt: f64, le: f64) -> Bounds {
    Bounds { gt: Some(gt), le: Some(le), ..Bounds::default() }
}

pub fn at_least(ge: f64) -> Bounds {
    Bounds { ge: Some(ge), ..Bounds::default() }
}

pub fn greater(gt: f64) -> Bounds {
    Bounds { gt: Some(gt), ..Bounds::default() }
}

pub fn opt(ty: Ty) -> Ty {
    Ty::Optional(Box::new(ty))
}

pub fn list(item: Ty, min: usize, max: usize) -> Ty {
    Ty::List { item: Box::new(item), min, max }
}

pub fn dict() -> Ty {
    Ty::Dict(Box::new(Ty::Any))
}

/// Field with a default value.
pub fn field(name: &'static str, ty: Ty, default: Value) -> Field {
    Field { name, ty, default: Some(default), after: None }
}

pub fn required(name: &'static str, ty: Ty) -> Field {
    Field { name, ty, default: None, after: None }
}

impl Field {
    pub fn after(mut self, f: FieldAfter) -> Self {
        self.after = Some(f);
        self
    }
}

fn push(errors: &mut Vec<FieldError>, kind: &str, loc: &[Value], msg: String, input: &Value, ctx: Option<Value>) {
    errors.push(FieldError { kind: kind.into(), loc: loc.to_vec(), msg, input: input.clone(), ctx });
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn check_bounds(x: f64, b: &Bounds, int: bool, loc: &[Value], input: &Value, errors: &mut Vec<FieldError>) -> bool {
    let limit = |v: f64| if int { json!(v as i64) } else { json!(v) };
    // Checked in the order in which pydantic-core applies the constraints.
    let checks: [(Option<f64>, bool, &str, &str, &str); 4] = [
        (b.le, b.le.is_some_and(|l| x <= l), "less_than_equal", "less than or equal to", "le"),
        (b.lt, b.lt.is_some_and(|l| x < l), "less_than", "less than", "lt"),
        (b.ge, b.ge.is_some_and(|l| x >= l), "greater_than_equal", "greater than or equal to", "ge"),
        (b.gt, b.gt.is_some_and(|l| x > l), "greater_than", "greater than", "gt"),
    ];
    for (bound, ok, kind, words, key) in checks {
        if let (Some(l), false) = (bound, ok) {
            let shown = if l.abs() >= 1e5 { format!("{l}") } else { fmt_g(l) };
            push(errors, kind, loc, format!("Input should be {words} {shown}"), input, Some(json!({ key: limit(l) })));
            return false;
        }
    }
    true
}

fn quoted(options: &[String]) -> String {
    match options {
        [] => String::new(),
        [one] => one.clone(),
        [head @ .., last] => format!("{} or {last}", head.join(", ")),
    }
}

impl Ty {
    pub fn validate(&self, v: &Value, loc: &mut Vec<Value>, errors: &mut Vec<FieldError>) -> Option<Value> {
        match self {
            Ty::Any => Some(v.clone()),
            Ty::Optional(inner) => {
                if v.is_null() {
                    Some(Value::Null)
                } else {
                    inner.validate(v, loc, errors)
                }
            }
            Ty::Bool => bool_value(v, loc, errors).map(Value::Bool),
            Ty::Str { min, max } => {
                let Some(s) = v.as_str() else {
                    push(errors, "string_type", loc, "Input should be a valid string".into(), v, None);
                    return None;
                };
                let n = s.chars().count();
                if n < *min {
                    let msg = format!("String should have at least {min} character{}", plural(*min));
                    push(errors, "string_too_short", loc, msg, v, Some(json!({"min_length": min})));
                    return None;
                }
                if n > *max {
                    let msg = format!("String should have at most {max} character{}", plural(*max));
                    push(errors, "string_too_long", loc, msg, v, Some(json!({"max_length": max})));
                    return None;
                }
                Some(v.clone())
            }
            Ty::Pattern(pattern, matches) => {
                let Some(s) = v.as_str() else {
                    push(errors, "string_type", loc, "Input should be a valid string".into(), v, None);
                    return None;
                };
                if !matches(s) {
                    let msg = format!("String should match pattern '{pattern}'");
                    push(errors, "string_pattern_mismatch", loc, msg, v, Some(json!({"pattern": pattern})));
                    return None;
                }
                Some(v.clone())
            }
            Ty::Float(b) => {
                let x = float_value(v, loc, errors)?;
                check_bounds(x, b, false, loc, v, errors).then(|| json!(x))
            }
            Ty::Int(b) => {
                let x = int_value(v, loc, errors)?;
                check_bounds(x as f64, b, true, loc, v, errors).then(|| json!(x))
            }
            Ty::Literal(options) => {
                if v.as_str().is_some_and(|s| options.contains(&s)) {
                    return Some(v.clone());
                }
                let expected = quoted(&options.iter().map(|o| format!("'{o}'")).collect::<Vec<_>>());
                push(
                    errors,
                    "literal_error",
                    loc,
                    format!("Input should be {expected}"),
                    v,
                    Some(json!({"expected": expected})),
                );
                None
            }
            Ty::IntLiteral(options) => {
                let x = v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64));
                if let Some(x) = x.filter(|x| options.contains(x)) {
                    return Some(json!(x));
                }
                let expected = quoted(&options.iter().map(i64::to_string).collect::<Vec<_>>());
                push(
                    errors,
                    "literal_error",
                    loc,
                    format!("Input should be {expected}"),
                    v,
                    Some(json!({"expected": expected})),
                );
                None
            }
            Ty::List { item, min, max } => {
                let Some(a) = v.as_array() else {
                    push(errors, "list_type", loc, "Input should be a valid list".into(), v, None);
                    return None;
                };
                if a.len() > *max {
                    let msg = format!(
                        "List should have at most {max} item{} after validation, not {}",
                        plural(*max),
                        a.len()
                    );
                    let ctx = json!({"field_type": "List", "max_length": max, "actual_length": a.len()});
                    push(errors, "too_long", loc, msg, v, Some(ctx));
                    return None;
                }
                let before = errors.len();
                let mut out = Vec::with_capacity(a.len());
                for (i, x) in a.iter().enumerate() {
                    loc.push(json!(i));
                    if let Some(x) = item.validate(x, loc, errors) {
                        out.push(x);
                    }
                    loc.pop();
                }
                if errors.len() > before {
                    return None;
                }
                if a.len() < *min {
                    let msg = format!(
                        "List should have at least {min} item{} after validation, not {}",
                        plural(*min),
                        a.len()
                    );
                    let ctx = json!({"field_type": "List", "min_length": min, "actual_length": a.len()});
                    push(errors, "too_short", loc, msg, v, Some(ctx));
                    return None;
                }
                Some(Value::Array(out))
            }
            Ty::Dict(item) => {
                let Some(m) = v.as_object() else {
                    push(errors, "dict_type", loc, "Input should be a valid dictionary".into(), v, None);
                    return None;
                };
                let before = errors.len();
                let mut out = Map::new();
                for (k, x) in m {
                    loc.push(json!(k));
                    if let Some(x) = item.validate(x, loc, errors) {
                        out.insert(k.clone(), x);
                    }
                    loc.pop();
                }
                (errors.len() == before).then_some(Value::Object(out))
            }
            Ty::Model(model) => model().check(v, loc, errors).map(Value::Object),
            Ty::Custom(f) => f(v, loc, errors),
        }
    }
}

fn float_value(v: &Value, loc: &[Value], errors: &mut Vec<FieldError>) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::String(s) => {
            let x = parse_py_float(s);
            if x.is_none() {
                let msg = "Input should be a valid number, unable to parse string as a number";
                push(errors, "float_parsing", loc, msg.into(), v, None);
            }
            x
        }
        _ => {
            push(errors, "float_type", loc, "Input should be a valid number".into(), v, None);
            None
        }
    }
}

fn int_value(v: &Value, loc: &[Value], errors: &mut Vec<FieldError>) -> Option<i64> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Some(i);
            }
            let f = n.as_f64().unwrap_or(f64::NAN);
            if f.fract() == 0.0 {
                return Some(f as i64);
            }
            let msg = "Input should be a valid integer, got a number with a fractional part";
            push(errors, "int_from_float", loc, msg.into(), v, None);
            None
        }
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(s) => {
            let t = s.trim().replace('_', "");
            let t = t.strip_suffix(".0").unwrap_or(&t);
            let x = t.parse().ok();
            if x.is_none() {
                let msg = "Input should be a valid integer, unable to parse string as an integer";
                push(errors, "int_parsing", loc, msg.into(), v, None);
            }
            x
        }
        _ => {
            push(errors, "int_type", loc, "Input should be a valid integer".into(), v, None);
            None
        }
    }
}

fn bool_value(v: &Value, loc: &[Value], errors: &mut Vec<FieldError>) -> Option<bool> {
    let parsed = match v {
        Value::Bool(b) => return Some(*b),
        Value::Number(n) => match n.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            _ => None,
        },
        Value::String(s) => match s.to_lowercase().as_str() {
            "0" | "off" | "f" | "false" | "n" | "no" => Some(false),
            "1" | "on" | "t" | "true" | "y" | "yes" => Some(true),
            _ => None,
        },
        _ => {
            push(errors, "bool_type", loc, "Input should be a valid boolean".into(), v, None);
            return None;
        }
    };
    if parsed.is_none() {
        let msg = "Input should be a valid boolean, unable to interpret input";
        push(errors, "bool_parsing", loc, msg.into(), v, None);
    }
    parsed
}

pub fn value_error(errors: &mut Vec<FieldError>, loc: &[Value], msg: &str, input: &Value) {
    push(errors, "value_error", loc, format!("Value error, {msg}"), input, Some(json!({"error": {}})));
}

impl Model {
    pub fn check(&self, v: &Value, loc: &mut Vec<Value>, errors: &mut Vec<FieldError>) -> Option<Object> {
        let Some(m) = v.as_object() else {
            let msg = format!("Input should be a valid dictionary or instance of {}", self.name);
            push(errors, "model_type", loc, msg, v, Some(json!({"class_name": self.name})));
            return None;
        };
        let before = errors.len();
        let mut out = Map::new();
        for f in &self.fields {
            loc.push(json!(f.name));
            match (m.get(f.name), &f.default) {
                (Some(x), _) => {
                    if let Some(y) = f.ty.validate(x, loc, errors) {
                        match f.after.map_or(Ok(y.clone()), |g| g(y)) {
                            Ok(y) => {
                                out.insert(f.name.into(), y);
                            }
                            Err(msg) => value_error(errors, loc, &msg, x),
                        }
                    }
                }
                (None, Some(d)) => {
                    out.insert(f.name.into(), d.clone());
                }
                (None, None) => push(errors, "missing", loc, "Field required".into(), v, None),
            }
            loc.pop();
        }
        if errors.len() > before {
            return None;
        }
        if let Some(Err(msg)) = self.after.map(|g| g(&mut out)) {
            value_error(errors, loc, &msg, v);
            return None;
        }
        Some(out)
    }

    /// Validates `v` and returns the normalized object, or every error found.
    pub fn validate(&self, v: &Value) -> crate::Result<Object> {
        let mut errors = Vec::new();
        self.check(v, &mut Vec::new(), &mut errors)
            .ok_or_else(|| Error::Validation { model: self.name.to_string(), errors })
    }
}
