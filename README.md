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

[Try the app](#try-the-app) · [Test a cable](#test-a-cable) · [For AI agents](#for-ai-agents) · [Mac CLI](scripts/README.md)

</div>

## Try the app

**Start from source.** Download the named source archive and SHA256SUMS from the same release. From the download directory, run `shasum -a 256 -c SHA256SUMS` on macOS or `sha256sum -c SHA256SUMS` on Linux. Extract the archive only after verification.

**Have an agent set up your bench.** On a Mac with a trusted wired Linux peer, follow the [one-time MCP setup](mcp/README.md#prepare-a-peer-and-open-copperbench). Then ask your agent to prepare the peer and open CopperBench. Check the selected adapter, click **Run test**, and watch the replies and transfer results arrive.

**On Wi-Fi?** Try the [simulated workflow](mcp/README.md#try-a-simulation-in-opencode) or use the desktop demo below. No peer is required.

Install Node.js 24, stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). From the source directory, run

```sh
cd desktop
npm ci
npm run tauri dev
```

Choose **Demo adapter** and **Run simulation** to explore a result without sending test traffic. Simulation is available only in debug builds.

<details>
<summary>See a Full test in action</summary>

![Simulated Full test showing the latency trace grow over 50 replies, upload and download measured in sequence, and a passing result saved to History](docs/images/simulation.gif)

</details>

| Platform | What you can do today |
| --- | --- |
| [macOS](desktop/README.md) | Run live Quick and Full tests with a wired adapter and Xcode Command Line Tools. |
| [Linux](docs/LINUX_TESTING.md) | Inspect supported wired adapters for speed, duplex and error counters. |
| [Windows 11](docs/WINDOWS_TESTING.md) | Check link availability and try the simulated workflow in a debug build. |

## Test a cable

1. **Start with Quick.** Connect a known-good cable and choose your Ethernet adapter. Set the target to the speed you expect. Quick checks the negotiated link, duplex, interface errors and 50 pings to your IPv4 gateway.
2. **Add Full for throughput.** Use [iPerf3 and a trusted wired peer](docs/PEER.md) on the same subnet. CopperBench measures upload and download separately. The transfers can briefly saturate your LAN.
3. **Change one thing.** Select the result in History and choose **Pin baseline**. Keep the same ports, peer and settings. Swap the cable and run again to see the difference.

A 10 Gbps server can still sit behind a 1 Gbps switch port. Enter the server’s **negotiated port speed** if you know it. A slow result can come from either computer, the switch or the cable. CopperBench screens the whole path. It cannot certify a cable category or locate a broken pin.

History stays local. Cable labels are optional. [Compare runs, set reference thresholds or export results](desktop/README.md).

## For AI agents

Use the [MCP setup guide](mcp/README.md#prepare-a-peer-and-open-copperbench) to build from verified source and approve a fixed peer and app path. Once connected, give your agent this prompt.

> Use only CopperBench MCP. Call prepare_peer. If it succeeds, call launch_desktop once in the same session. Tell me the server port speed or say it is unknown. Leave the test for me to start. If either tool is missing or fails, stop and tell me why.

For offline evaluation, follow the [OpenCode simulation walkthrough](mcp/README.md#try-a-simulation-in-opencode). The [tool schemas](mcp/tool-contract.json) describe all supported builds. Discover available tools with `tools/list`. Release builds grant nothing by default. Agents cannot start client measurements or read saved history through MCP.

## Contributing

See the [development and testing guide](CONTRIBUTING.md), [desktop architecture](desktop/README.md) and [original SwiftUI app and CLI](scripts/README.md).

Copyright 2026 Tyler Pettitt · [Apache 2.0](LICENSE) · [Notice](NOTICE)

Wallpaper by the National Park Service · [Sunrise Over an Ocean of Fog](https://commons.wikimedia.org/wiki/File:Sunrise_Over_an_Ocean_of_Fog_%281a4e617c-155d-451f-6752-e10e365ac5cf%29.jpg)
