# Changelog

## v0.1.3

- Live tests now skip destinations outside the selected Ethernet adapter’s directly connected private IPv4 subnet.
- The optional MCP server keeps SSH alias login settings and connects directly to the approved LAN address.
- The desktop app blocks navigation to external sites. The README explains what stays local and how optional clients handle data.

## v0.1.2

- Launch the desktop demo from a fresh checkout with the new quick start.
- Find setup and testing instructions for macOS, Linux and Windows 11 in separate sections.
- Use [AGENTS.md](AGENTS.md) to guide a coding agent through installation and verification.

## v0.1.1

The README now shows the app icon and links directly to the macOS, Linux and Windows 11 guides from the platform badges.

## v0.1.0

CopperBench’s first source release helps you compare Ethernet cables on a working LAN.

- On macOS, run Quick to check the link and gateway replies. Add a wired iPerf3 peer for separate upload and download measurements in Full.
- Pin a baseline, compare saved runs, export CSV or print one result with its cable label hidden by default.
- Inspect supported Ethernet adapters on Linux and check link availability on Windows 11. Debug builds include offline simulations.
- Use the opt-in MCP server to prepare a Linux peer and open the configured Mac app. You choose when to start the test. The release server exposes no tools by default.

Build locally from source. This version includes no prebuilt installers. Measurements cover the whole network path and cannot certify a cable category.
