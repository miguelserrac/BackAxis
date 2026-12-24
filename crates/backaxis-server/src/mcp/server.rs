//! The tools as an MCP server. The protocol is handled by the official SDK.

use std::sync::Arc;

use backaxis_engine::validate::Object;
use backaxis_engine::VERSION;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, CustomRequest, CustomResult, ErrorCode,
    GetPromptRequestParams, GetPromptResponse, Implementation, ListToolsResult, PaginatedRequestParams,
    ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServiceExt};
use serde_json::{json, Value};

use super::service::McpService;
use super::tools::TOOLS;

const INSTRUCTIONS: &str = "BackAxis is a local backtesting engine. Typical flow: list_strategies to see strategy \
    ids, parameters and risk presets; get_market_data_summary to check a ticker (data is cached locally and only \
    missing candles are downloaded); run_backtest for KPIs and validation warnings; get_trade_log with the returned \
    run_id for individual trades; compare_strategies, optimize_parameters, run_walk_forward and run_monte_carlo to \
    validate robustness. Percent fields use percent units (0.1 means 0.1%). Signals are computed on bar close and \
    filled on the next bar open. Results are simulations, not investment advice.";

/// Methods with required parameters. The SDK hands them over as unknown when those are wrong.
const WITH_PARAMS: [&str; 4] = ["initialize", "tools/call", "resources/read", "prompts/get"];

#[derive(Clone)]
pub struct Handler(pub Arc<McpService>);

impl Handler {
    async fn run(&self, name: String, arguments: Object) -> Result<Value, String> {
        let service = self.0.clone();
        let failed = format!("Error executing tool {name}");
        tokio::task::spawn_blocking(move || service.call(&name, arguments)).await.unwrap_or(Err(failed))
    }
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        let capabilities = json!({
            "prompts": {"listChanged": false},
            "resources": {"listChanged": false, "subscribe": false},
            "tools": {"listChanged": false},
        });
        let capabilities: ServerCapabilities = serde_json::from_value(capabilities).unwrap_or_default();
        let mut info = Implementation::new("backaxis", VERSION);
        info.title = Some("BackAxis".into());
        info.website_url = Some(env!("CARGO_PKG_REPOSITORY").into());
        ServerConfig::new(capabilities).with_server_info(info).with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(TOOLS.iter().map(|t| t.tool.clone()).collect()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        TOOLS.iter().find(|t| t.name() == name).map(|t| t.tool.clone())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let result = match self.run(request.name.into_owned(), request.arguments.unwrap_or_default()).await {
            Ok(value) => {
                let mut result = CallToolResult::success(vec![ContentBlock::text(value.to_string())]);
                result.structured_content = Some(value);
                result
            }
            // The assistant reads the message and corrects its call.
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        };
        Ok(result.into())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let uri = request.uri;
        Err(ErrorData::invalid_params(format!("Unknown resource: {uri}"), Some(json!({"uri": uri}))))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        Err(ErrorData::invalid_params(format!("Unknown prompt: {}", request.name), None))
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        _: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        if WITH_PARAMS.contains(&request.method.as_str()) {
            return Err(ErrorData::invalid_params("Invalid request parameters", Some(json!(""))));
        }
        Err(ErrorData::new(ErrorCode::METHOD_NOT_FOUND, "Method not found", Some(json!(request.method))))
    }
}

/// Serves the tools over standard input and output until the client closes them.
pub async fn serve_stdio(service: McpService) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let server = Handler(Arc::new(service)).serve(rmcp::transport::stdio()).await?;
    server.waiting().await?;
    Ok(())
}
