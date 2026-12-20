# CopperBench MCP server

The desktop app works on its own. For [installation help](../AGENTS.md), start with the onboarding guide.

The optional MCP server runs locally over stdio. Your agent can prepare a wired Linux peer and open the configured Mac dashboard. Inspection and simulation can also run headlessly.

The [tool schemas](tool-contract.json) cover every platform and build. Call `tools/list` to see what this process allows. Release builds start with **zero tools**. Review the [security model](#launch-policy) before granting access to local network details.

For LAN-only use, run the agent and model locally with external services disabled. A remote model provider can receive prompts and tool output even when the MCP server itself uses only local stdio.

## Prepare a peer and open CopperBench

Use a Mac with Ethernet, iPerf3, Node 24, stable Rust and the [desktop prerequisites](../desktop/README.md#try-the-dashboard). Use a Linux peer on the same trusted wired subnet with Python 3, iproute2 and a known SSH host key. Verify the SSH alias and wired IPv4 address yourself. The server has no authentication, so keep TCP 5201 off the internet.

Use a trusted SSH alias for the username, port and identity. CopperBench connects directly to the approved [LAN address](../docs/PEER.md#local-addresses) and disables proxy jumps and forwarding. Verify the host key for that address before connecting.

**One-time build.** Start in a trusted [source checkout](../README.md#quick-start). Give your build agent the repository root and this prompt.

> Check the prerequisites. Follow the macOS build steps in desktop/README.md and verify the local signature. Return to the repository root. Run `cargo build --locked --release --manifest-path mcp/Cargo.toml`. Report both absolute paths. Prepare the dedicated client configuration below using my approved SSH alias, address and app path. Show it to me before applying it. Do not change global settings or start a test.

**Choose the peer permission.** The example reuses a [wired iPerf3 server](../docs/PEER.md) bound to the exact address. For a peer with iPerf3 installed but stopped, replace `--existing-peer` with `--allow-peer-start`. This permits starting `/usr/bin/iperf3` on that address for ten minutes with GNU timeout. The first preparation attempt consumes the start grant even on timeout. Later calls in that process can only check an existing listener. Neither option installs software, uses sudo or changes firewall rules. An existing listener stays running. The port check cannot identify the listening application.

**Connect your agent.** Replace the example paths and `bench-peer,10.42.0.2` with the approved values. Use an absolute, canonical path to the app in a trusted directory. Merge only into a dedicated OpenCode profile. Check its permissions and restart the client. The build step occurs before switching to this restricted profile.

```json
{
  "permission": {
    "*": "deny",
    "copperbench_prepare_peer": "allow",
    "copperbench_launch_desktop": "allow"
  },
  "mcp": {
    "copperbench": {
      "type": "local",
      "command": [
        "/absolute/path/to/copperbench/mcp/target/release/copperbench-mcp",
        "--existing-peer=bench-peer,10.42.0.2",
        "--allow-launch=/absolute/path/to/copperbench/desktop/src-tauri/target/release/bundle/macos/CopperBench.app",
        "--audit"
      ]
    }
  }
}
```

**For each session**, ask the agent to call `prepare_peer`, then `launch_desktop` within 60 seconds. Both tools take zero arguments. A speed of zero means unknown. The Mac checks the app signature and identifier, opens one new window per MCP process and fills in Full mode, server and port speed. Close older windows to avoid confusion. Confirm the selected adapter and target, then click **Run test**. The handoff saves no profile and sends no test traffic.

## Try a simulation in OpenCode

From the repository root with stable Rust installed, build the debug server.

```sh
cargo build --locked --manifest-path mcp/Cargo.toml
```

Use a fresh, dedicated OpenCode profile for this exercise. Replace the example path with the absolute path to the executable. Use `.exe` on Windows. Restart the client after configuration changes.

This example was tested with OpenCode 1.4.11. It denies other tools, including shell commands. Verify the effective permissions in your client before testing. If your version uses a different permission format, configure the equivalent restriction first. An agent may try other tools when a capability is missing. CopperBench cannot control what the client allows outside MCP.

```json
{
  "permission": {
    "*": "deny",
    "copperbench_simulate": "allow"
  },
  "mcp": {
    "copperbench": {
      "type": "local",
      "command": ["/absolute/path/to/copperbench/mcp/target/debug/copperbench-mcp", "--audit"]
    }
  }
}
```

Try this prompt without granting adapter access.

> Use CopperBench’s `simulate` tool with only `{"target_mbps":2500,"peer_mbps":1000}`. Keep the default healthy Full scenario. Report `simulated` and `result.status` from the tool response. If the tool is unavailable, stop and say so.

Check the tool call in the transcript. Expect `simulated: true` and `result.status: LIMITED` because the peer is slower than the target. If no tool appears, verify the client launched the debug binary. Inspection grants cannot enable simulation.

## Build and connect

From the repository root with stable Rust installed, run

```sh
cargo build --locked --release --manifest-path mcp/Cargo.toml
cargo test --locked --manifest-path mcp/Cargo.toml
cargo test --locked --release --manifest-path mcp/Cargo.toml
```

The integration test starts a server in an empty directory and uses an SDK client to discover the tools, exercise the scenarios, reject invalid input and check local adapter discovery on supported systems.

Point your MCP client at the absolute path to `mcp/target/release/copperbench-mcp` (append `.exe` on Windows). For example, in a Codex TOML configuration use

```toml
[mcp_servers.copperbench]
command = "/absolute/path/to/copperbench/mcp/target/release/copperbench-mcp"
```

## Launch policy

Simulation requires a debug build. Windows release builds have no tools yet. Only grant inspection to a trusted client. Its logs and transcripts may retain local network details.

For a trusted macOS or Linux workflow, add this line under the server command above to allow local inventory and minimal audit events on stderr.

```toml
args = ["--allow-inventory", "--audit"]
```

On Linux, add `--allow-route` only when the client needs local route checks. The two inspection grants are independent. The agent cannot initiate ping or throughput measurements. Unknown or unsupported options fail startup. The client should drain stderr and apply its own approval, retention and process limits.

## Tools

- **list_adapters** takes no arguments. It returns local device names and speeds on macOS and Linux. On macOS the embedded probe uses the system Python from Command Line Tools. Linux reads sysfs and also returns duplex, carrier and cumulative interface counters as decimal strings. A null measurement is unavailable. The driver filter can omit physical devices. Windows has no inventory grant.
- **simulate** (debug builds only) uses the desktop scoring engine and returns a synthetic result with `simulated` set to true. It never connects to the invented addresses in the returned row. The default is a healthy full gigabit simulation. No data is saved to history.
- **check_route** is available on Linux with iproute2. It checks the current kernel route to a private IPv4 destination against the selected wired interface and its expected local IPv4 address. It sends no test packets.

To test a slower peer, build without `--release`, launch `mcp/target/debug/copperbench-mcp`, and pass these arguments to `simulate`.

```json
{"mode":"full","target_mbps":2500,"peer_mbps":1000,"scenario":"healthy"}
```

Expect `result.status` to be `LIMITED`. Speeds are 100, 1000, 2500, 5000 or 10000 Mbps. Modes are `quick` and `full`. Choose `healthy`, `loss` or `downshift` in either mode. A downshift requires a target above 100 Mbps. Only Full accepts a peer speed or the `slow` and `busy` scenarios.

### Check a Linux route

With both inspection grants, call `list_adapters` first. With route access alone, supply a known device name. Copy the exact device name and use the IPv4 address assigned to it as `source`. Supply a distinct private peer as `destination`. The following addresses are examples.

```json
{"device":"eth0","source":"10.42.0.3","destination":"10.42.0.2"}
```

The server queries `ip -j -4 route get` without forcing a device or source so a Wi-Fi fallback remains visible. A successful response includes `matches: true` and echoes the three inputs. A failed check returns a tool error with `matches: false` and an explanation. Malformed arguments can fail schema validation before the tool runs.

The match describes a single route snapshot. It cannot guarantee peer reachability, a direct cable path or the route of a future connection. A missing link, unexpected source, ambiguous result or unsupported route attribute prevents confirmation.

This version exposes no live measurements, server profiles, saved history, filesystem tools or shell commands. An MCP client may forward tool output to its model provider. Only connect clients you trust with local adapter metadata and private addresses.
