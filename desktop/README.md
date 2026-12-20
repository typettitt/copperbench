# CopperBench desktop

This prototype uses Tauri 2, Rust, SQLite and React with TypeScript. Active measurements require macOS and the Python diagnostics. Release builds omit demo controls and reject simulation requests. Existing saved simulations retain their source labels. The Windows 11 native simulation passed in a signed-in desktop session.

On Linux, select a supported wired adapter to inspect its link state, speed, duplex and interface counters. CopperBench reads sysfs on each idle refresh without sending test traffic. Cumulative errors can predate the current cable. An unavailable counter is distinct from zero. The driver filter omits some real adapters and cannot identify every emulated device. Debug builds in virtual machines can use the demo adapter.

## Connection and results

While the window is visible and idle, CopperBench checks the local link about every 1.75 seconds. Probing pauses during measurements. The header shows the current connection independently of the saved result. Windows reports link availability only. On macOS, losing the selected Ethernet link dims the instrument and blocks live tests even when Wi-Fi is active. Full tests also require a verified direct route through that adapter. Saved history remains available. Debug builds also retain simulation access.

After a confirmed disconnect and reconnect of the selected live Mac adapter, change the label or choose **Reuse label**. A new test always requires a separate click. A brief link interruption between probes may go undetected.

Cable labels are optional. Leave the field empty to save a run as **Unlabeled**. For numbered labels, **Next 02** advances Desk 01 to Desk 02 without starting a test. Full gauges mark saved minimum rates when available. Quick results leave unmeasured throughput blank.

Choose a saved run and select **Pin baseline** in History. Select another run to see changes from the baseline. Quick compares latency, jitter and peak. Full compares latency and both transfer rates. The app checks that the adapter, mode, speeds, gateway and Full peer match. Pinning lasts for the session and leaves stored results and scoring unchanged.

## Reports and sender statistics

Select a result and choose **Print report** in History. Only the selected run is included. The cable label is hidden unless you enable it for that preview. Check the system print preview for browser headers and footers before sharing.

Live Full results show TCP retransmission counts when the sender statistics are available. A zero is a measured count. An unavailable count tells you nothing about whether retransmissions occurred. These counts do not change the verdict or version 1 CSV.

## CSV import

Import trusted UTF-8 files only. A single import accepts 32 MiB, 50,000 data rows, 64 unique nonempty column names and 128 KiB per record including the header and CSV formatting. Split larger exports into smaller files with the same header. The required columns are `time`, `device`, `cable` and `status`. Status must be PASS, CHECK, REVIEW, LIMITED, INCONCLUSIVE or legacy FAIL. CopperBench drops unknown columns, assigns new local IDs and rolls back the whole import on error.

## Reference runs

For a live Full check on Mac, choose **Reference run** when a matching saved pass is available. Each direction must meet the higher of 80% of the target or 90% of the reference rate, rounded to one decimal place. Use a known-good cable on the same path. Compatible imported rows can appear here, so select only measurements you trust. The adapter, target, peer and server must match. **No reference** restores the standard thresholds. A history pin alone never changes scoring.

## Local server profiles

In a Full test on a live Mac adapter, save a private IPv4 address under a name and optionally record the server link speed. Select a saved profile to use it, edit or delete it, or choose Custom to enter a temporary address. Profiles are stored locally in the WebView. Quick checks and simulations omit saved endpoints. See [wired peer setup and troubleshooting](../docs/PEER.md).

## Try the dashboard

Install Node 24, stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. From this directory run

```sh
npm ci
npm run tauri dev
```

To build a local macOS app without starting the development server, run these commands from the repository root instead.

```sh
cd desktop
npm ci
npm run tauri -- build --bundles app
codesign --force --sign - src-tauri/target/release/bundle/macos/CopperBench.app
codesign --verify --deep --strict src-tauri/target/release/bundle/macos/CopperBench.app
```

The bundle is at `desktop/src-tauri/target/release/bundle/macos/CopperBench.app`. The ad hoc signature is for local testing only. It does not install or enable the separate [MCP server](../mcp/README.md).

To install the local build for just your user, first make sure there is no existing `CopperBench.app` in your home Applications folder. From `desktop` run

```sh
ditto src-tauri/target/release/bundle/macos/CopperBench.app "$HOME/Applications/CopperBench.app"
codesign --verify --deep --strict "$HOME/Applications/CopperBench.app"
```

If Cargo is unavailable after a local rustup install on macOS, run `source "$HOME/.cargo/env"`. The Vite server alone has no native backend.

1. Leave **Demo adapter** selected. Choose **Full** and **Healthy connection**. Run a simulation and inspect the throughput, latency trace and saved row.
2. Set **Target link speed** to 2500 Mbps and **Server port speed** to 1000 Mbps. A completed Full run shows LIMITED. Select the first row to compare it with the current settings.
3. Choose **Packet loss** or **Server busy** to exercise CHECK or INCONCLUSIVE. Cancel a run during download and verify that no new row appears.
4. For live tests on a Mac, select a physical Ethernet adapter, optionally enter a label and choose Quick. Full uses a private IPv4 iPerf3 peer on that adapter's subnet. Follow the [Mac setup guide](../README.md). Reference selection is still in the original app.

## Architecture

- `src/useDiagnostics.ts` handles adapter selection, the Tauri event channel, cancellation and history. `Readings.tsx` and `HistoryPanel.tsx` render the active or selected result.
- `src-tauri/src/main.rs` owns single-run state and native file dialogs. `engine.rs` validates requests and simulates the version 1 event and result contract. `platform.rs` routes physical Mac tests to the bundled scripts. Those scripts still score physical runs.
- `store.rs` keeps completed runs in `runs.sqlite3` in the application-local data directory for `app.copperbench.desktop`. This is separate from the SwiftUI CSV. History shows the latest 200 inserts. Simulations use device `demo`. CSV import appends rows in a transaction, including duplicates if you repeat an import. Export includes all runs, addresses, labels and traces. Keep it private.
- The [test guide](../CONTRIBUTING.md) separates shared Rust scoring checks, the Mac bridge, mocked browser interactions, the native WebView and physical hardware.

For a local macOS development bundle run `../scripts/build-desktop.sh` from this directory. The resulting app is in `src-tauri/target/debug/bundle/macos/`. It is a development artifact and has not been notarized.

## Choosing speeds

**Target link speed** is the rate you expect from the cable under test. The initial target is 1000 Mbps. A faster supported rate observed on that adapter raises the suggestion for this session. A downshift never lowers it. A manual selection overrides the suggestion for that adapter until you select **Auto**, quit or reload.

**Server port speed** is the negotiated Ethernet speed at the other computer. Select a saved profile or leave it unknown if unsure. A 10 Gbps server can test a 1 Gbps connection. A 1 Gbps server cannot verify a 10 Gbps target. A lower link rate alone cannot identify which cable or port is responsible.

## Test progress

The stage strip follows actual link, ping and transfer events. Ping shows the number of replies out of 50. Live upload and download gauges show a measured average only after iPerf3 finishes that direction. A dash means no value is available. The orange marker is the minimum for passing, not a measured speed. The chart plots received replies in order. Simulations use synthetic data.

Sample updates go directly to the chart and reply counter. There is no additional polling during the test or per-frame JavaScript timer. The simulator keeps all 50 readings and sends up to 11 sample updates per run. A hardware comparison with the UI on and off is still required to quantify measurement overhead.
