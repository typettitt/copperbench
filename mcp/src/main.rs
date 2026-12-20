//! A GUI-independent MCP endpoint. No Tauri runtime, database or TCP listener.
#[cfg(debug_assertions)]
#[path = "../../desktop/src-tauri/src/engine.rs"]
mod engine;
mod inventory;
#[cfg(target_os = "macos")]
mod peer;
mod policy;
#[cfg(debug_assertions)]
mod simulation;
use policy::{Controls, Policy};
use rmcp::model::{CallToolRequestParams, CallToolResponse};
#[cfg(target_os = "linux")]
#[path = "../../desktop/src-tauri/src/linux.rs"]
mod linux;
#[cfg(target_os = "linux")]
#[path = "../../desktop/src-tauri/src/route.rs"]
mod route;
#[cfg(target_os = "linux")]
mod route_check;
#[cfg(target_os = "linux")]
use rmcp::{handler::server::wrapper::Parameters, schemars};

use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::router::tool::ToolRouter,
    model::{CallToolResult, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};

use serde_json::json;

#[derive(Clone)]
struct Bench {
    tool_router: ToolRouter<Self>,
    controls: std::sync::Arc<Controls>,
}

#[tool_router]
impl Bench {
    #[tool(
        description = "Read local Ethernet adapter names and link speeds without sending packets. Missing speed is unknown. Driver filters can omit real devices.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_adapters(&self) -> CallToolResult {
        match inventory::read().await {
            Ok(ports) => CallToolResult::structured(
                json!({"platform":std::env::consts::OS,"adapters":ports}),
            ),
            Err(message) => CallToolResult::structured_error(json!({"error":message})),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Bench {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let gate = &self.controls;
        let name = match request.name.as_ref() {
            #[cfg(debug_assertions)]
            "simulate" => "simulate",
            "list_adapters" if gate.policy.inventory => "list_adapters",
            "check_route" if gate.policy.route => "check_route",
            #[cfg(target_os = "macos")]
            "prepare_peer" if gate.policy.peer.is_some() => "prepare_peer",
            #[cfg(target_os = "macos")]
            "launch_desktop" if gate.policy.app.is_some() => "launch_desktop",
            _ => "unknown",
        };
        let reject = |outcome, message: &'static str| {
            gate.log(name, outcome);
            Ok(CallToolResult::structured_error(json!({"error":message})).into())
        };
        if !gate.admit(false) {
            return reject(
                "rate_limited",
                "Rate limit reached. Retry after one second.",
            );
        }
        if name == "unknown" || !self.tool_router.has_route(name) {
            gate.log(name, "denied");
            return Err(rmcp::ErrorData::invalid_params("Tool not available.", None));
        }
        let _permit = if name == "simulate" {
            None
        } else {
            if !gate.admit(true) {
                return reject(
                    "rate_limited",
                    "Rate limit reached. Retry after one second.",
                );
            }
            let Ok(permit) = gate.probe_slot.try_acquire() else {
                return reject("busy", "Another local check is running.");
            };
            Some(permit)
        };
        if matches!(name, "list_adapters" | "prepare_peer" | "launch_desktop")
            && request
                .arguments
                .as_ref()
                .is_some_and(|args| !args.is_empty())
        {
            return reject("invalid", "This tool takes no arguments.");
        }
        // Serde Option also accepts explicit null, unlike the advertised integer enum.
        if request
            .arguments
            .as_ref()
            .is_some_and(|a| a.values().any(|v| !v.is_string() && !v.is_u64()))
        {
            return reject("invalid", "Invalid tool arguments. Check the input schema.");
        }
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        match self.tool_router.call(call).await {
            Ok(CallToolResponse::Complete(result)) => {
                // The SDK's deserialization errors may quote untrusted arguments.
                if result.is_error == Some(true) && result.structured_content.is_none() {
                    return reject("invalid", "Invalid tool arguments. Check the input schema.");
                }
                gate.log(
                    name,
                    if result.is_error == Some(true) {
                        "error"
                    } else {
                        "ok"
                    },
                );
                Ok(result.into())
            }
            _ => reject("invalid", "Invalid tool request."),
        }
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new(env!("CARGO_PKG_NAME"),env!("CARGO_PKG_VERSION")))
            .with_instructions("CopperBench. Adapter readings describe the current link only. Host checks require explicit launch grants.")
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let policy = Policy::parse(std::env::args_os().skip(1))?;
    let mut tool_router = Bench::tool_router();
    #[cfg(debug_assertions)]
    tool_router.merge(Bench::simulation_tools());
    #[cfg(target_os = "linux")]
    if policy.route {
        tool_router.merge(Bench::linux_tools());
    }
    #[cfg(target_os = "macos")]
    if policy.peer.is_some() {
        tool_router.merge(Bench::peer_tools());
    }
    // Deny new routes until the launch policy and dispatch explicitly admit them.
    tool_router.map.retain(|name, _| match name.as_ref() {
        #[cfg(debug_assertions)]
        "simulate" => true,
        "list_adapters" => policy.inventory,
        "check_route" => policy.route,
        #[cfg(target_os = "macos")]
        "prepare_peer" => policy.peer.is_some(),
        #[cfg(target_os = "macos")]
        "launch_desktop" => policy.app.is_some(),
        _ => false,
    });
    for name in ["list_adapters", "prepare_peer", "launch_desktop"] {
        let Some(route) = tool_router.map.get_mut(name) else {
            continue;
        };
        std::sync::Arc::make_mut(&mut route.attr.input_schema)
            .insert("additionalProperties".into(), json!(false));
    }
    let server = Bench {
        tool_router,
        controls: std::sync::Arc::new(Controls::new(policy)),
    };
    let (input, output) = rmcp::transport::stdio();
    let transport = rmcp::transport::async_rw::AsyncRwTransport::new_server(input, output)
        .with_max_line_length(64 * 1024);
    server.serve(transport).await?.waiting().await?;
    Ok(())
}
