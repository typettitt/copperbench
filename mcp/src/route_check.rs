use super::{Bench, CallToolResult, Parameters, json, schemars, tool, tool_router};
use crate::inventory;
use serde::Deserialize;
use std::{net::Ipv4Addr, path::Path, time::Duration};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RouteCheck {
    /// Exact wired device name from list_adapters.
    device: String,
    /// Expected private IPv4 address of this device.
    source: Ipv4Addr,
    /// Private IPv4 address of the intended local peer.
    destination: Ipv4Addr,
}

impl RouteCheck {
    async fn verify(&self) -> Result<(), String> {
        if !self.source.is_private()
            || !self.destination.is_private()
            || self.source == self.destination
        {
            return Err("Supply two distinct private IPv4 addresses.".into());
        }
        if !inventory::valid_device(&self.device) {
            return Err("Unknown wired adapter.".into());
        }
        let ports = inventory::wired().await?;
        let selected = ports
            .iter()
            .find(|p| p.dev == self.device)
            .ok_or("Unknown wired adapter.")?;
        // Never force the route. Asking for an output device can hide a Wi-Fi fallback.
        let ip = ["/usr/sbin/ip", "/usr/bin/ip", "/sbin/ip", "/bin/ip"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
            .ok_or("Install iproute2 for route inspection.")?;
        let mut cmd = inventory::local::command(ip);
        cmd.args(["-j", "-4", "route", "get"])
            .arg(self.destination.to_string());
        let stdout = inventory::local::output(cmd, 8192, Duration::from_secs(3)).await?;
        crate::route::verify_route(&stdout, selected, self.source, self.destination)
            .map_err(|e| e.to_string())
    }
}

#[tool_router(router = linux_tools, vis = "pub(super)")]
impl Bench {
    #[tool(
        description = "Compare a Linux kernel route to an expected wired interface and source IPv4 address. Use distinct private IPv4 addresses. This snapshot sends no test packets and cannot establish reachability or throughput.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn check_route(&self, Parameters(check): Parameters<RouteCheck>) -> CallToolResult {
        match check.verify().await {
            Ok(()) => CallToolResult::structured(
                json!({"matches":true,"device":check.device,"source":check.source,"destination":check.destination}),
            ),
            Err(message) => {
                CallToolResult::structured_error(json!({"matches":false,"error":message}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn invalid_route_arguments_stop_before_inspection() {
        let input = json!({"device":"eth0","source":"10.42.0.3","destination":"10.42.0.2"});
        for (field, value) in [
            ("source", "127.0.0.1"),
            ("source", "10.42.0.2"),
            ("destination", "192.0.2.1"),
            ("device", "xxxxxxxxxxxxxxxx"),
            ("device", "a/b"),
        ] {
            let mut args = input.clone();
            args[field] = json!(value);
            let check = serde_json::from_value::<RouteCheck>(args).unwrap();
            let message = check.verify().await.unwrap_err();
            assert_eq!(
                message,
                if field == "device" {
                    "Unknown wired adapter."
                } else {
                    "Supply two distinct private IPv4 addresses."
                }
            );
        }
        for (field, value) in [
            ("source", "::1"),
            ("destination", "example.invalid"),
            ("unexpected", "field"),
        ] {
            let mut args = input.clone();
            args[field] = json!(value);
            assert!(serde_json::from_value::<RouteCheck>(args).is_err());
        }
    }
}
