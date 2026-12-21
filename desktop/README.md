# CopperBench desktop

## Try the dashboard

Install Node.js 24, stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. On macOS, install Xcode Command Line Tools with `xcode-select --install` if needed. Mac live tests use `/usr/bin/python3`. If Cargo is missing after installing Rust, run `source "$HOME/.cargo/env"` in your Mac terminal.

From the repository root, run

```sh
cd desktop
npm ci
npm run tauri dev
```

Use the desktop window for these steps. Opening Vite in a browser alone leaves the native backend unavailable.

1. Keep **Demo adapter** selected. Choose **Full** and **Healthy connection**, then **Run simulation**. Check the latency trace and the new entry in **History**.
2. Set **Target link speed** to 2500 Mbps and **Server port speed** to 1000 Mbps. Run again. **LIMITED** means the peer is too slow to verify the target.
3. Try **Packet loss** or **Server busy**. Cancel a run during download and check that no new row appears.

## Use a physical connection

Select your Ethernet adapter, set the target link speed and try **Quick** first. For **Full**, install iPerf3 on the client and [set up a trusted wired peer](../docs/PEER.md) on the same private IPv4 subnet. See [reference runs](#reference-runs) for comparisons against a known-good cable.

On [Linux](../docs/LINUX_TESTING.md#live-checks) and [Windows 11](../docs/WINDOWS_TESTING.md#live-checks), live tests are experimental. Physical validation covers one gigabit path. Open **Link details** to inspect the adapter before testing. Packet and error totals can predate the current cable. Some drivers omit required information, and adapters without live support may only show inspection controls.

## Build the macOS app

This release build opens without a development server and omits the demo controls. From the repository root, run

```sh
cd desktop
npm ci
npm run tauri -- build --bundles app
codesign --force --sign - src-tauri/target/release/bundle/macos/CopperBench.app
codesign --verify --deep --strict src-tauri/target/release/bundle/macos/CopperBench.app
```

The bundle is at `desktop/src-tauri/target/release/bundle/macos/CopperBench.app`. The ad hoc signature is for local testing only. It does not install or enable the separate [MCP server](../mcp/README.md).

To install and open the app for your account, continue from `desktop`. These commands leave an existing installation untouched.

```sh
app="$HOME/Applications/CopperBench.app"
if [ -e "$app" ] || [ -L "$app" ]; then
  echo "Already installed at $app"
else
  mkdir -p "$HOME/Applications" &&
    ditto src-tauri/target/release/bundle/macos/CopperBench.app "$app" &&
    codesign --verify --deep --strict "$app" &&
    open "$app"
fi
```

## Connection and results

While the window is visible and idle, CopperBench checks the local link about every 1.75 seconds. Probing pauses during measurements. The header shows the current connection independently of the saved result. Set the target speed to flag a slow link without sending traffic. Losing the selected Ethernet link dims the instrument and blocks live tests even when Wi-Fi is active. Full tests also require a verified direct route through that adapter. Saved history remains available. Debug builds also retain simulation access.

After a confirmed disconnect and reconnect of the selected live adapter, change the label or choose **Reuse label**. A new test always requires a separate click. A brief link interruption between probes may go undetected.

Cable labels are optional. Leave the field empty to save a run as **Unlabeled**. For numbered labels, **Next 02** advances Desk 01 to Desk 02 without starting a test. Full gauges mark saved minimum rates when available. Quick results leave unmeasured throughput blank.

Choose a saved run and select **Pin baseline** in History. Select another run to see changes from the baseline. Quick compares latency, jitter and peak. Full compares latency and both transfer rates. The app checks that the adapter, mode, speeds, gateway and Full peer match. Pinning lasts for the session and leaves stored results and scoring unchanged.

## Reports and sender statistics

Select a result and choose **Print report** in History. Only the selected run is included. The cable label is hidden unless you enable it for that preview. Check the system print preview for browser headers and footers before sharing.

Live Full results show TCP retransmission counts when the sender statistics are available. A zero is a measured count. An unavailable count tells you nothing about whether retransmissions occurred. These counts do not change the verdict or version 1 CSV.

## CSV import

Import trusted UTF-8 files only. A single import accepts 32 MiB, 50,000 data rows, 64 unique nonempty column names and 128 KiB per record including the header and CSV formatting. Split larger exports into smaller files with the same header. The required columns are `time`, `device`, `cable` and `status`. Status must be PASS, CHECK, REVIEW, LIMITED, INCONCLUSIVE or legacy FAIL. CopperBench drops unknown columns, assigns new local IDs and rolls back the whole import on error.

## Reference runs

For a live Full check, choose **Reference run** when a matching saved pass is available. Each direction must meet the higher of 80% of the target or 90% of the reference rate, rounded to one decimal place. Use a known-good cable on the same path. Compatible imported rows can appear here, so select only measurements you trust. The adapter, target, peer and server must match. **No reference** restores the standard thresholds. A history pin alone never changes scoring.

## Local server profiles

In a Full test on a live adapter, save a private IPv4 address under a name and optionally record the server link speed. Select a saved profile to use it, edit or delete it, or choose Custom to enter a temporary address. Profiles are stored locally in the WebView. Quick checks and simulations omit saved endpoints. See [wired peer setup and troubleshooting](../docs/PEER.md).

## Choosing speeds

**Target link speed** is the rate you expect from the cable under test. The initial target is 1000 Mbps. A faster supported rate observed on that adapter raises the suggestion for this session. A downshift never lowers it. A manual selection overrides the suggestion for that adapter until you select **Auto**, quit or reload.

**Server port speed** is the negotiated Ethernet speed at the other computer. Select a saved profile or leave it unknown if unsure. A 10 Gbps server can test a 1 Gbps connection. A 1 Gbps server cannot verify a 10 Gbps target. A lower link rate alone cannot identify which cable or port is responsible.

## Test progress

The stage strip follows actual link, ping and transfer events. Ping shows the number of replies out of 50. Live upload and download gauges show a measured average only after iPerf3 finishes that direction. A dash means no value is available. The orange marker is the minimum for passing, not a measured speed. The chart plots received replies in order. Simulations use synthetic data.

Sample updates go directly to the chart and reply counter. The UI pauses idle polling during the test. Native checks continue to monitor the selected network path. The simulator keeps all 50 readings and sends up to 11 sample updates per run. A hardware comparison with the UI on and off is still required to quantify measurement overhead.

## Architecture

- `src/useDiagnostics.ts` handles adapter selection, the Tauri event channel, cancellation and history. `Readings.tsx` and `HistoryPanel.tsx` render the active or selected result.
- `src-tauri/src/main.rs` owns single-run state and native file dialogs. `engine.rs` validates requests and simulates the version 1 event and result contract. `platform.rs` routes physical Mac tests to the bundled scripts. Those scripts score Mac runs. Linux and Windows share orchestration in `live.rs` and scoring in `scoring.rs`. The platform backends in `linux_live.rs` and `windows_live.rs` handle routes, interface binding and measurement tools.
- `store.rs` keeps completed runs in `runs.sqlite3` in the application-local data directory for `app.copperbench.desktop`. This is separate from the SwiftUI CSV. History shows the latest 200 inserts. Simulations use device `demo`. CSV import appends rows in a transaction, including duplicates if you repeat an import. Export includes all runs, addresses, labels and traces. Keep it private.
- The [test guide](../CONTRIBUTING.md) separates shared Rust scoring checks, the Mac bridge, mocked browser interactions, the native WebView and physical hardware.

For a local macOS development bundle run `../scripts/build-desktop.sh` from this directory. The resulting app is in `src-tauri/target/debug/bundle/macos/`. It is a development artifact and has not been notarized.
