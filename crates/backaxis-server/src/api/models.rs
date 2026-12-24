//! Requests that only the HTTP API uses.

use backaxis_engine::schemas::{backtest_model, optional, timeframe, Request};
use backaxis_engine::studies::Item;
use backaxis_engine::validate::{
    at_least, between, dict, field, float, greater, list, required, string, text, Bounds, Model, Ty,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

fn timeframe_type() -> Ty {
    timeframe("").ty
}

#[derive(Deserialize)]
pub struct IndicatorsRequest {
    pub symbol: String,
    pub timeframe: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub items: Vec<Item>,
}

fn indicator_model() -> Model {
    let fields = vec![required("type", string()), field("params", dict(), json!({}))];
    Model { name: "IndicatorItem", fields, after: None }
}

impl Request for IndicatorsRequest {
    fn model() -> Model {
        let fields = vec![
            required("symbol", string()),
            timeframe("timeframe"),
            optional("start", string()),
            optional("end", string()),
            field("items", list(Ty::Model(indicator_model), 0, 12), json!([])),
        ];
        Model { name: "IndicatorsRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct CustomStrategyRequest {
    pub name: String,
    pub spec: Map<String, Value>,
}

impl Request for CustomStrategyRequest {
    fn model() -> Model {
        let fields = vec![required("name", text(1, 120)), required("spec", dict())];
        Model { name: "CustomStrategyRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct WatchlistRequest {
    pub name: String,
    pub symbols: Vec<String>,
}

impl Request for WatchlistRequest {
    fn model() -> Model {
        let fields = vec![required("name", text(1, 80)), field("symbols", list(string(), 0, 200), json!([]))];
        Model { name: "WatchlistRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct SnapshotUpdate {
    pub name: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
}

impl Request for SnapshotUpdate {
    fn model() -> Model {
        let fields = vec![
            optional("name", text(1, 120)),
            optional("tags", list(string(), 0, usize::MAX)),
            optional("notes", text(0, 5000)),
        ];
        Model { name: "SnapshotUpdate", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct RestoreRequest {
    pub data: Value,
    pub replace: bool,
}

impl Request for RestoreRequest {
    fn model() -> Model {
        let fields = vec![required("data", dict()), field("replace", Ty::Bool, json!(false))];
        Model { name: "RestoreRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct CsvImportRequest {
    pub name: String,
    pub content: String,
    pub timeframe: Option<String>,
}

impl Request for CsvImportRequest {
    fn model() -> Model {
        let fields = vec![
            required("name", text(1, 128)),
            required("content", text(10, usize::MAX)),
            optional("timeframe", timeframe_type()),
        ];
        Model { name: "CsvImportRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct SaveBacktestRequest {
    pub name: String,
    pub request: Value,
    pub summary: Value,
    pub tags: Vec<String>,
    pub notes: String,
    pub curve: Value,
    pub repro: Value,
}

impl Request for SaveBacktestRequest {
    fn model() -> Model {
        let point = list(float(), 0, usize::MAX);
        let fields = vec![
            required("name", text(1, 120)),
            required("request", Ty::Model(backtest_model)),
            field("summary", dict(), json!({})),
            field("tags", list(string(), 0, 20), json!([])),
            field("notes", text(0, 5000), json!("")),
            field("curve", list(point, 0, 2000), json!([])),
            field("repro", dict(), json!({})),
        ];
        Model { name: "SaveBacktestRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct SeriesRef {
    pub symbol: String,
    pub timeframe: String,
}

impl Request for SeriesRef {
    fn model() -> Model {
        let fields = vec![required("symbol", string()), required("timeframe", timeframe_type())];
        Model { name: "SeriesRef", fields, after: None }
    }
}

pub fn paper_trade_model() -> Model {
    let time = || Ty::Int(Bounds::default());
    let price = || Ty::Float(greater(0.0));
    let amount = || Ty::Float(at_least(0.0));
    let clean = |v: Value| Ok(json!(v.as_str().unwrap_or("").trim().to_uppercase()));
    let fields = vec![
        required("symbol", text(1, 64)).after(clean),
        field("strategy", text(0, 120), json!("")),
        field("reference", text(0, 200), json!("")),
        field("direction", Ty::IntLiteral(&[1, -1]), json!(1)),
        optional("signal_time", time()),
        optional("signal_price", price()),
        optional("entry_time", time()),
        optional("entry_price", price()),
        field("quantity", amount(), json!(0.0)),
        optional("stop_loss", price()),
        optional("take_profit", price()),
        optional("exit_time", time()),
        optional("exit_price", price()),
        field("fees", amount(), json!(0.0)),
        optional("expected_return_pct", Ty::Float(between(-100.0, 10_000.0))),
        field("notes", text(0, 2000), json!("")),
        field("source", Ty::Literal(&["manual", "scanner", "backtest"]), json!("manual")),
    ];
    Model { name: "PaperTradeRequest", fields, after: None }
}

#[derive(Deserialize)]
pub struct NotifyRequest {
    pub event: String,
    pub title: String,
    pub body: String,
}

impl Request for NotifyRequest {
    fn model() -> Model {
        let fields = vec![
            required("event", Ty::Literal(&["jobs", "breakers", "engine", "scanner", "test"])),
            required("title", text(1, 200)),
            field("body", text(0, 1500), json!("")),
        ];
        Model { name: "NotifyRequest", fields, after: None }
    }
}

#[derive(Deserialize)]
pub struct WebhookTestRequest {
    pub channel: String,
}

impl Request for WebhookTestRequest {
    fn model() -> Model {
        let fields = vec![field("channel", Ty::Literal(&["discord", "telegram", "all"]), json!("all"))];
        Model { name: "WebhookTestRequest", fields, after: None }
    }
}
