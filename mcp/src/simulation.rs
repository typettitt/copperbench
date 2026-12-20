//! Developer-only tools. This module is absent in optimized distribution builds.
use super::{Bench, engine};
use rmcp::{
    handler::server::wrapper::Parameters, model::CallToolResult, schemars, tool, tool_router,
};
use serde::Deserialize;
use serde_json::json;
use std::{sync::atomic::AtomicBool, time::Duration};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Simulation {
    /// Expected Ethernet speed in Mbps. Defaults to 1000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "rate_schema")]
    target_mbps: Option<u32>,
    /// Simulated server speed for Full mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "rate_schema")]
    peer_mbps: Option<u32>,
    /// Use lowercase mode values only: 'full' includes transfers, 'quick' omits them.
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    scenario: Scenario,
}

fn rate_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"integer","enum":[100,1000,2500,5000,10000]})
}

#[derive(Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Quick,
    #[default]
    Full,
}

#[derive(Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Scenario {
    #[default]
    Healthy,
    Slow,
    Downshift,
    Loss,
    Busy,
}

impl Simulation {
    fn run(self) -> engine::Result<engine::Row> {
        let full = matches!(self.mode, Mode::Full);
        let target = self.target_mbps.unwrap_or(1000);
        let req = engine::Request {
            device: "demo".into(),
            label: "MCP simulation".into(),
            reference_id: None,
            target,
            full,
            peer: self.peer_mbps,
            server: String::new(),
            scenario: match self.scenario {
                Scenario::Healthy => "healthy",
                Scenario::Busy => "busy",
                Scenario::Downshift => "downshift",
                Scenario::Loss => "loss",
                Scenario::Slow => "slow",
            }
            .into(),
        };
        engine::simulate(&req, &AtomicBool::new(false), &|_| Ok(()), Duration::ZERO)
    }
}

#[tool_router(router = simulation_tools, vis = "pub(super)")]
impl Bench {
    #[tool(
        description = "Simulate a cable test. The mode must be lowercase 'full' or 'quick'. Defaults to 'full' on a healthy gigabit link. Sends no traffic, saves no history and cannot establish cable health.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn simulate(&self, Parameters(args): Parameters<Simulation>) -> CallToolResult {
        match args.run() {
            Ok(row) => CallToolResult::structured(json!({"simulated":true,"result":row})),
            Err(message) => CallToolResult::structured_error(json!({"error":message})),
        }
    }
}
