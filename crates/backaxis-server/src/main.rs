//! Console executable: the MCP server over standard input and output, or the HTTP API without
//! the desktop application.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use backaxis_server::api::{listen, App, Options, StdioCommand};
use backaxis_server::config::{default_data_dir, CACHE_DB_NAME};
use backaxis_server::data::market::MarketData;
use backaxis_server::logging;
use backaxis_server::mcp::serve_stdio;
use backaxis_server::mcp::service::{Limits, McpService};
use backaxis_server::services::Services;
use backaxis_server::store::Store;
use log::LevelFilter;

const PROGRAM: &str = "backaxis-engine";
const USAGE: &str = "\
Usage: backaxis-engine [options]

  --mcp               Serve the MCP tools over standard input and output instead of the HTTP API
  --data-dir <DIR>    Directory of backaxis_cache.db
  --log-dir <DIR>     Directory of backend.log (default: <data dir>/logs)
  --log-level <LEVEL> error, warning, info or debug (default: info)
  --host <HOST>       Loopback address to listen on (127.0.0.1 or localhost)
  --port <PORT>       Port of the HTTP API (default: 8765)
  -h, --help          Show this help
";

struct Args {
    mcp: bool,
    port: u16,
    data_dir: PathBuf,
    log_dir: PathBuf,
    log_level: LevelFilter,
}

fn parse_level(name: &str) -> Option<LevelFilter> {
    match name.to_ascii_lowercase().as_str() {
        "critical" => Some(LevelFilter::Error),
        "warning" => Some(LevelFilter::Warn),
        other => other.parse().ok(),
    }
}

/// `None` asks for the help.
fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Args>, String> {
    let mut out = Args {
        mcp: false,
        port: std::env::var("BACKAXIS_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765),
        data_dir: default_data_dir(),
        log_dir: PathBuf::new(),
        log_level: LevelFilter::Info,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (arg, None),
        };
        match name.as_str() {
            "--mcp" => {
                out.mcp = true;
                continue;
            }
            "-h" | "--help" => return Ok(None),
            "--data-dir" | "--log-dir" | "--log-level" | "--host" | "--port" => {}
            _ => return Err(format!("unknown option {name}")),
        }
        let value = inline.or_else(|| args.next()).ok_or_else(|| format!("{name} needs a value"))?;
        let invalid = || format!("{name}: invalid value '{value}'");
        match name.as_str() {
            "--data-dir" => out.data_dir = value.into(),
            "--log-dir" => out.log_dir = value.into(),
            "--log-level" => out.log_level = parse_level(&value).ok_or_else(invalid)?,
            "--port" => out.port = value.parse().map_err(|_| invalid())?,
            _ if ["127.0.0.1", "localhost"].contains(&value.as_str()) => {}
            _ => return Err("--host must be a loopback address; the engine is never exposed to the network".into()),
        }
    }
    if out.log_dir.as_os_str().is_empty() {
        out.log_dir = out.data_dir.join("logs");
    }
    Ok(Some(out))
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

async fn run(args: Args) -> Result<(), Failure> {
    if args.mcp {
        let store = Arc::new(Store::open(args.data_dir.join(CACHE_DB_NAME))?);
        let services = Arc::new(Services::new(MarketData::new(store)));
        let service = McpService::new(services, Arc::default(), None, Limits::default());
        return serve_stdio(service).await;
    }
    let stdio = StdioCommand { program: std::env::current_exe()?, args: Vec::new() };
    let listener = listen(args.port).await?;
    let port = listener.local_addr()?.port();
    let app = App::open(&args.data_dir, Options { port, log_dir: args.log_dir, stdio })?;
    println!("BACKAXIS_ENGINE_READY http://127.0.0.1:{port}");
    Ok(app.serve(listener).await?)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(problem) => {
            eprintln!("{USAGE}\n{PROGRAM}: {problem}");
            return ExitCode::from(2);
        }
    };
    // Standard output carries the protocol, so the log also goes to standard error.
    if let Err(e) = logging::init(&args.log_dir, args.log_level) {
        eprintln!("{PROGRAM}: log file unavailable: {e}");
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("{PROGRAM}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(run(args));
    // A read of standard input cannot be interrupted.
    runtime.shutdown_background();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("{e}");
            eprintln!("{PROGRAM}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Option<Args>, String> {
        parse_args(line.split_whitespace().map(str::to_string))
    }

    #[test]
    fn test_engine_refuses_non_loopback_host() {
        assert!(parse("--host 0.0.0.0 --port 9999").is_err_and(|e| e.contains("loopback")));
        assert!(parse("--host 127.0.0.1 --port 9999").is_ok_and(|a| a.is_some_and(|a| a.port == 9999)));
    }

    #[test]
    fn options_take_a_value_in_both_forms() {
        let args = parse("--mcp --data-dir=/tmp/x --log-level warning").unwrap().unwrap();
        assert!(args.mcp && args.data_dir.ends_with("tmp/x") && args.log_level == LevelFilter::Warn);
        assert!(parse("--port").is_err() && parse("--port x").is_err() && parse("--nope 1").is_err());
        assert!(parse("--help").unwrap().is_none());
    }
}
