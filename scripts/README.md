# Original SwiftUI app and Mac CLI

Run commands from the repository root.

Use a Mac with SwiftUI support, Xcode Command Line Tools (including Swift and Python 3), and an Ethernet adapter. Full mode also needs [iPerf3](https://github.com/esnet/iperf) on both machines. The current app is locally signed for development.

```sh
python3 -m unittest discover -s tests
./scripts/build.sh
open build/CopperBench.app
```

1. Connect the adapter to a live LAN with IPv4 DHCP and a gateway that answers pings. Grant local network access when prompted.
2. Start with a known-good cable. Choose the expected link speed beside **Test mode** (default 1000 Mbps). Enter a unique label and run **Quick** to check negotiation, full duplex, gateway latency, packet loss and interface errors.
3. For **Full**, install the Mac client with `brew install iperf3` if needed. Enter a wired server's IPv4 address on the same subnet. Open the speed settings again to enter its negotiated link rate if known. Two sequential five-second TCP transfers measure upload and download. Avoid saturating the LAN during calls or games.
4. Keep the same ports and peer. Swap one cable, repeat, and compare saved measurements. Select a row to view it again.

For the terminal workflow, run `./scripts/test-cables.command --help`. Omit `--server` for a quick check. The GUI starts in Quick mode on first launch.

### Automated tests

Run `./scripts/test.sh` from a logged-in Mac desktop for unit tests, simulated CLI and SwiftUI workflows, and a development build. Use `./scripts/test.sh cli` or `./scripts/test.sh dashboard` for one end-to-end suite. The tests use temporary history and simulated network tools. See the [test guide](../tests/e2e/README.md) for coverage and individual cases.

### Local server

See [wired peer setup and troubleshooting](../docs/PEER.md) for first-run checks.

Use an existing trusted iPerf3 server or run this from the checkout on a wired machine with Docker Compose v2 supporting inline Dockerfiles. Replace the example IP with that machine's own LAN address.

```sh
export COPPERBENCH_BIND_IP=10.42.0.2
docker compose -f server/compose.yaml up -d --build
# After testing, from the same shell
docker compose -f server/compose.yaml down
```

This optional service listens on TCP 5201 without authentication. Limit access to trusted test clients and keep it off the public internet. It restarts with Docker unless stopped. The Mac app never provisions a server.

### Interpret results

| Result | Meaning |
| --- | --- |
| PASS | The selected checks succeeded. Quick mode does not measure throughput. |
| CHECK | Inspect the link, lost pings or new interface errors. Repeat with a known-good lead. |
| REVIEW | At least one TCP direction fell below its minimum. Check peer load and compare with a reference run. |
| LIMITED | The specified server link is slower than the target. Repeat with a faster peer. |
| INCONCLUSIVE | A measurement could not be completed. Check permissions, gateway, routing, server and client dependencies. |

This measures the entire path. A result cannot locate a bad pin, prove a cable category or isolate a switch, endpoint or termination fault by itself. The latency plot uses idle gateway round trips. TCP throughput does not predict game streaming latency.

### Link and TCP expectations

Select the minimum expected link in Mbps. A 100 Mbps TV can pass at 100. The same negotiation on a run targeting 1000 produces CHECK. Quick checks require full duplex. Full checks also require each TCP direction to reach 80% of the target. The default minimums are 80, 800, 2000, 4000 and 8000 Mbps for targets of 100, 1000, 2500, 5000 and 10000 Mbps respectively. These are screening defaults. A faster negotiated link only validates the selected target.

For example, this synthetic setup measures a 2.5 GbE link through a known gigabit server. A clean transfer returns LIMITED. Leave out `--peer-mbps` when the server rate is unknown. CopperBench cannot automatically determine peer link speed or CPU load. A slow measurement alone produces REVIEW.

```sh
./scripts/test-cables.command --once "Office" --target 2500 --server 10.42.0.2 --peer-mbps 1000
```

For a reference, run Full with a known-good cable and an idle, capable server. Keep the switch port fixed. Choose the saved pass in the speed settings or use `--reference` with its exact `time` from `--history`. The adapter, device, target, server and peer setting must match. Each direction must reach the higher of 80% of target and 90% of its reference speed, rounded to 0.1 Mbps. For example, a 940 Mbps upload raises a gigabit upload minimum to 846 Mbps. Cancel with the dashboard button or Ctrl-C in the terminal.

### Files and architecture

- `scripts/CopperBench.swift` renders the SwiftUI dashboard and consumes newline-delimited events from `scripts/cable_test.py`.
- `scripts/cable_test.py` handles hardware detection, interface-bound ping, counters and history. `scripts/cable_speed.py` runs the local iPerf3 client.
- `scripts/build.sh` compiles the app and packages the Python scripts and generated icon. Rebuild after editing the sources.
- Test labels, device names, LAN addresses and summary measurements stay in `~/CopperBench.csv`. Up to 50 recent ping traces are saved in `~/Library/Application Support/CopperBench/traces.json`. Use synthetic examples when filing issues or publishing screenshots.

Version 1 results share string fields across CSV, history and the final CLI event. `started_at` and `time` record start and finish with a UTC offset. Upload and download are from the Mac’s perspective. Empty fields mean unavailable and zero is a measurement. On the first new save, older CSV headers are extended atomically. Existing rows retain their values and have blank version and other unavailable fields.
