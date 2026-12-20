# CopperBench end-to-end tests

From the repository root run `./scripts/test.sh` for the unit tests, end-to-end tests and development build. Use `./scripts/test.sh cli` for terminal scenarios or `./scripts/test.sh dashboard` for SwiftUI workflows. The dashboard needs a logged-in macOS desktop and the Swift toolchain. No third-party test packages, Docker, physical adapter or running iPerf3 server are required.

To repeat one case, for example a cable disconnect during download, run

```sh
python3 -m unittest discover -s tests/e2e -k test_unplug_download -v
```

## What runs

Each case creates a temporary home, copies the current backend and runs it through a test-only entry point. The terminal cases use the real zsh launcher. The Swift driver runs a separately compiled dashboard in an invisible window with isolated preferences. It edits native text fields and sends mouse events directly to the window. Test-only geometry identifies the controls at their actual positions. The driver checks the resulting dashboard model, including selection, trace samples, saved records and cancellation. The normal app build excludes the driver, the layout hooks and the test entry point.

The backend launches child processes for networksetup, ifconfig, route, netstat, ping and iPerf3. Each simulated tool reads the current case and logs its arguments. A Python audit hook rejects unexpected program launches and socket operations in the backend. The temporary home holds the CSV, traces, tool calls and simulated device state. Cancellation cases wait until a specific process is running and verify its PID is gone before teardown.

## Extending coverage

- Add rate expectations to [rates.json](rates.json). Each case describes a Full run with a clean ping and counters. All rates are Mbps. Omit peer for an unknown server rate. Use null for a transfer that never ran. Zero represents a completed measurement. These fixtures can be reused by a different implementation.
- Add failure behavior to [fake.py](fake.py) and a corresponding case to [test_cli.py](test_cli.py). Assert the expected status and individual fields, including missing values.
- Add a dashboard interaction to [DashboardDriver.swift](DashboardDriver.swift) and its setup in [test_dashboard.py](test_dashboard.py). Use invented inputs only.

The suite checks simulated operating system responses and the local app workflow. Real adapter drivers, physical negotiation, LAN permissions, actual TCP performance, VoiceOver and visual layout still need separate verification.
