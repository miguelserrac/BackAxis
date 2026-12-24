//! Local services of BackAxis: storage, market data, HTTP API and MCP server.

pub mod api;
pub mod config;
pub mod data;
pub mod diagnostics;
pub mod events;
pub mod logging;
pub mod mcp;
pub mod paper;
pub mod plugins;
pub mod runs;
pub mod services;
pub mod store;
pub mod webhooks;

/// Random bytes from the operating system.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Every supported system has a random source; without one a token would not be safe.
    getrandom::fill(&mut bytes).expect("the system has no random source");
    bytes
}

pub(crate) fn random_hex() -> String {
    random::<16>().iter().map(|b| format!("{b:02x}")).collect()
}
