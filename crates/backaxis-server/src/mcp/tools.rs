//! The tools offered to MCP clients: their JSON schemas and the validation of the arguments.
//!
//! `tools.json` is the only definition of the arguments. Clients receive it as it is, and the
//! validation model of each tool is built from it.

use std::sync::LazyLock;

use backaxis_engine::error::FieldError;
use backaxis_engine::validate::{Bounds, Field, Model, Object, Ty, NO_LIMIT};
use rmcp::model::Tool;
use serde_json::{json, Value};

static SCHEMAS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json is valid"));

pub struct ToolSpec {
    pub tool: Tool,
    arguments: Model,
}

pub static TOOLS: LazyLock<Vec<ToolSpec>> = LazyLock::new(|| {
    let specs = SCHEMAS.as_array().into_iter().flatten().map(|schema| {
        let mut tool = schema.clone();
        tool["outputSchema"] = json!({"type": "object", "additionalProperties": true});
        ToolSpec {
            tool: serde_json::from_value(tool).expect("tools.json describes tools"),
            arguments: model(&schema["inputSchema"], format!("{}Arguments", text(&schema["name"]))),
        }
    });
    specs.collect()
});

fn text(v: &'static Value) -> &'static str {
    v.as_str().unwrap_or_default()
}

fn model(schema: &'static Value, name: String) -> Model {
    let required = |key: &str| schema["required"].as_array().is_some_and(|r| r.iter().any(|k| k == key));
    let fields = schema["properties"].as_object().into_iter().flatten().map(|(key, property)| Field {
        name: key,
        ty: ty(property),
        // An optional object without a declared default is empty.
        default: (!required(key)).then(|| property.get("default").cloned().unwrap_or_else(|| json!({}))),
        after: None,
    });
    Model { name: name.leak(), fields: fields.collect(), after: None }
}

/// Type of a value. The schemas only use the constructions handled here.
fn ty(schema: &'static Value) -> Ty {
    if let Some(reference) = schema.get("$ref") {
        return Ty::Model(if text(reference).ends_with("GridAxisInput") { grid_axis } else { strategy_choice });
    }
    if let Some(options) = schema["anyOf"].as_array() {
        let mut types = options.iter().filter(|o| o["type"] != "null");
        return match (types.next(), types.next()) {
            (Some(only), None) => Ty::Optional(Box::new(ty(only))),
            _ => Ty::Custom(scalar),
        };
    }
    if let Some(options) = schema["enum"].as_array() {
        return Ty::Literal(options.iter().map(text).collect::<Vec<_>>().leak());
    }
    let number = |key: &str| schema[key].as_f64();
    let size = |key: &str| schema[key].as_u64().map(|n| n as usize);
    let bounds = Bounds {
        gt: number("exclusiveMinimum"),
        ge: number("minimum"),
        lt: number("exclusiveMaximum"),
        le: number("maximum"),
    };
    match text(&schema["type"]) {
        "string" => Ty::Str { min: size("minLength").unwrap_or(0), max: size("maxLength").unwrap_or(NO_LIMIT) },
        "number" => Ty::Float(bounds),
        "integer" => Ty::Int(bounds),
        "boolean" => Ty::Bool,
        "array" => Ty::List {
            item: Box::new(ty(&schema["items"])),
            min: size("minItems").unwrap_or(0),
            max: size("maxItems").unwrap_or(NO_LIMIT),
        },
        _ => match schema.get("additionalProperties") {
            Some(item @ Value::Object(_)) => Ty::Dict(Box::new(ty(item))),
            _ => Ty::Dict(Box::new(Ty::Any)),
        },
    }
}

fn definition(name: &'static str) -> Model {
    let mut tools = SCHEMAS.as_array().into_iter().flatten();
    let schema = tools.find_map(|t| t["inputSchema"]["$defs"].get(name));
    model(schema.expect("tools.json defines its references"), name.to_string())
}

fn strategy_choice() -> Model {
    static MODEL: LazyLock<Model> = LazyLock::new(|| definition("StrategyChoice"));
    MODEL.clone()
}

fn grid_axis() -> Model {
    static MODEL: LazyLock<Model> = LazyLock::new(|| definition("GridAxisInput"));
    MODEL.clone()
}

/// Value of a strategy parameter: a number or a text.
fn scalar(v: &Value, loc: &mut Vec<Value>, errors: &mut Vec<FieldError>) -> Option<Value> {
    match v {
        Value::Number(_) | Value::String(_) => Some(v.clone()),
        Value::Bool(b) => Some(json!(f64::from(u8::from(*b)))),
        _ => {
            for (kind, name) in [("float", "number"), ("int", "integer"), ("str", "string")] {
                loc.push(json!(kind));
                let kind = if kind == "str" { "string_type".into() } else { format!("{kind}_type") };
                let msg = format!("Input should be a valid {name}");
                errors.push(FieldError { kind, loc: loc.clone(), msg, input: v.clone(), ctx: None });
                loc.pop();
            }
            None
        }
    }
}

/// Some clients send lists and objects as JSON inside a text.
fn unpacked(field: &Field, value: &Value) -> Option<Value> {
    let takes_text = |ty: &Ty| matches!(ty, Ty::Str { .. });
    let text = value.as_str()?;
    if takes_text(&field.ty) || matches!(&field.ty, Ty::Optional(inner) if takes_text(inner)) {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    matches!(parsed, Value::Array(_) | Value::Object(_) | Value::Null).then_some(parsed)
}

impl ToolSpec {
    pub fn name(&self) -> &str {
        &self.tool.name
    }

    /// Every argument, with its default when it was not sent. Unknown ones are ignored.
    pub fn arguments(&self, sent: Object) -> Result<Object, String> {
        let mut sent = sent;
        for field in &self.arguments.fields {
            if let Some(value) = sent.get(field.name).and_then(|v| unpacked(field, v)) {
                sent.insert(field.name.into(), value);
            }
        }
        let mut errors = Vec::new();
        self.arguments.check(&sent.into(), &mut Vec::new(), &mut errors).ok_or_else(|| self.explain(&errors))
    }

    fn explain(&self, errors: &[FieldError]) -> String {
        let n = errors.len();
        let mut out = format!("{n} validation error{} for {}", if n == 1 { "" } else { "s" }, self.arguments.name);
        for e in errors {
            let loc: Vec<String> = e.loc.iter().map(|p| p.as_str().map_or_else(|| p.to_string(), Into::into)).collect();
            let (loc, msg, kind) = (loc.join("."), &e.msg, &e.kind);
            out += &format!("\n{loc}\n  {msg} [type={kind}]");
            out += &format!("\n    For further information visit https://errors.pydantic.dev/2.14/v/{kind}");
        }
        out
    }
}
