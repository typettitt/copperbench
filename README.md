<p align="center">
  <img src="desktop/src-tauri/icons/icon.png" width="96" height="96" alt="CopperBench" />
</p>

<h1 align="center">CopperBench</h1>

<p align="center">
  <strong>Did swapping that Ethernet cable actually help?</strong><br />
  Compare link speed, packet loss, latency and throughput on your LAN before and after a cable swap.
</p>

<div align="center">

[![macOS](https://img.shields.io/badge/macOS-262626?style=for-the-badge&logo=apple&logoColor=white)](desktop/README.md)
[![Linux](https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&logo=linux&logoColor=black)](docs/LINUX_TESTING.md)
[![Windows 11](https://img.shields.io/badge/Windows%2011-0078D4?style=for-the-badge)](docs/WINDOWS_TESTING.md)

</div>

[![CopperBench showing a simulated gigabit pass with 50 replies, 936 Mbps upload and 948 Mbps download](docs/images/dashboard.jpg)](docs/images/dashboard.jpg)

*Simulated gigabit run. Both directions cleared the 800 Mbps minimum. Click the image for full resolution.*

<div align="center">

[Quick start](#quick-start) · [Platform support](#platform-support) · [Test a cable](#test-a-cable) · [Privacy](#privacy-and-network-traffic) · [For AI agents](#for-ai-agents) · [Mac CLI](scripts/README.md)

</div>

## Quick start

Try a simulated cable test on macOS, Linux or Windows 11. You can use Wi-Fi and skip the second computer.

CopperBench ships as source. Install Git, Node.js 24, stable Rust and the [Tauri prerequisites for your operating system](https://v2.tauri.app/start/prerequisites/). Open a terminal and run

```sh
git clone https://github.com/typettitt/copperbench.git
cd copperbench/desktop
npm ci
npm run tauri dev
```

If you already have the source, start in the `desktop` folder and run just the two npm commands. In Windows PowerShell, use `npm.cmd` if script execution is restricted.

When the window opens, leave **Demo adapter** selected, choose **Full** and **Healthy connection**, then click **Run simulation**. Watch the replies and transfer speeds appear. The result goes into **History** without sending test traffic.

<details>
<summary>See a Full test in action</summary>

![Simulated Full test showing the latency trace grow over 50 replies, upload and download measured in sequence, and a passing result saved to History](docs/images/simulation.gif)

</details>

## Platform support

The demo is available in debug builds on all three platforms. For physical connections, choose your platform below.

| Platform | What you can check |
| --- | --- |
| [macOS](desktop/README.md) | Run live Quick and Full tests with a wired adapter and Xcode Command Line Tools. |
| [Linux](docs/LINUX_TESTING.md) | Inspect wired links and try experimental Quick and Full tests with iproute2 and Linux ICMP socket access. |
| [Windows 11](docs/WINDOWS_TESTING.md) | Inspect wired links and try experimental Quick and Full tests with Windows IP Helper and Windows PowerShell. |

## Test a cable

Linux and Windows passed Quick and Full on one wired gigabit path using the desktop measurement backends over SSH. Testing with other adapter families, link rates and physical disconnects is still open. Check the platform guide above before testing. On all platforms, use a supported wired adapter with a private IPv4 address and a gateway that answers pings on the same subnet. CopperBench stops if it cannot verify a direct route through the selected adapter.

1. **Start with Quick.** Connect a known-good cable and choose your Ethernet adapter. Set the target to the speed you expect. Quick checks the negotiated link and duplex before sending 50 pings to the gateway and checking interface errors. A slower link can end the test early.
2. **Add Full for throughput.** Use [iPerf3 and a trusted wired peer](docs/PEER.md) on the same subnet. CopperBench measures upload and download separately. The transfers can briefly saturate your LAN.
3. **Change one thing.** Select the result in History and choose **Pin baseline**. Keep the same ports, peer and settings. Swap the cable and run again to see the difference.

A 10 Gbps server can still sit behind a 1 Gbps switch port. Enter the server’s **negotiated port speed** if you know it. A slow result can come from either computer, the switch or the cable. CopperBench screens the whole path. It cannot certify a cable category or locate a broken pin.

Cable labels are optional. [Compare runs, set reference thresholds or export results](desktop/README.md).

## Privacy and network traffic

**Your measurements stay on your computer.** CopperBench requires no account and has no analytics or automatic uploads. Live tests contact only your gateway and the wired peer you choose on your [local IPv4 subnet](docs/PEER.md#local-addresses).

Building from source downloads dependencies. Optional AI clients and [Windows WebView2](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy) have their own privacy settings.

## For AI agents

For help installing CopperBench, point your coding agent to [AGENTS.md](AGENTS.md). You can run the desktop app without an agent or MCP.

To have an agent prepare a wired Linux peer and open the Mac app, follow the [one-time MCP setup](mcp/README.md#prepare-a-peer-and-open-copperbench). Once connected, try this prompt.

> Use only CopperBench MCP. Call prepare_peer. If it succeeds, call launch_desktop once in the same session. Tell me the server port speed or say it is unknown. Leave the test for me to start. If either tool is missing or fails, stop and tell me why.

To try MCP without a peer, follow the [OpenCode simulation walkthrough](mcp/README.md#try-a-simulation-in-opencode). The [tool schemas](mcp/tool-contract.json) describe all supported builds. Discover available tools with `tools/list`. Release builds grant nothing by default. Agents cannot start client measurements or read saved history through MCP.

## Contributing

See the [development and testing guide](CONTRIBUTING.md), [desktop architecture](desktop/README.md#architecture) and [original SwiftUI app and CLI](scripts/README.md).

Copyright 2026 Tyler Pettitt · [Apache 2.0](LICENSE) · [Notice](NOTICE)

Wallpaper by the National Park Service · [Sunrise Over an Ocean of Fog](https://commons.wikimedia.org/wiki/File:Sunrise_Over_an_Ocean_of_Fog_%281a4e617c-155d-451f-6752-e10e365ac5cf%29.jpg)
