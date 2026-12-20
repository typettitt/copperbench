# Linux desktop test in a VM

Use a disposable x86-64 Linux VM for packaging, rendering and simulated workflow checks. An emulated network card reports the guest link. It cannot establish the speed, error counters or condition of the host’s physical cable.

## Prepare the guest

1. For a full local build, start with Debian 12 or 13 Desktop, two virtual CPUs, 6 GB of RAM and about 40 GB of disk if the host has capacity.
2. Use a normal non-root account. Outbound access is needed for package downloads. No inbound service, forwarded port, shared home directory, SSH key or repository token is required.
3. Install Python 3, Node 24, stable Rust with Clippy and rustfmt, and the [Tauri Linux build dependencies](https://v2.tauri.app/start/prerequisites/). Install Chromium system dependencies for Playwright. A headless guest also needs Xvfb and xauth.
4. In the directory containing the reviewed archive and SHA256SUMS, compare the SHA256SUMS entry with the reviewed digest. Stop on any mismatch. Run the following in Bash. The first npm install makes the locked [Playwright CLI](https://playwright.dev/docs/browsers#install-system-dependencies) available to install Chromium libraries. The suite repeats the clean install.

```bash
(
  set -e -o pipefail
  sha256sum -c SHA256SUMS
  tar -xzf CopperBench-v0.1.0-source.tar.gz
  cd CopperBench
  uname -m
  pkg-config --modversion webkit2gtk-4.1
  node -v
  rustc -V
  (cd desktop && npm ci && npx playwright install-deps chromium)
  CARGO_BUILD_JOBS=1 ./scripts/test-linux.sh 2>&1 | tee ../linux-test.log
)
```

For a headless guest, prefix the script with `xvfb-run -a` after the variable assignment. The example uses one Rust build job to limit memory pressure. The native smoke workflow uses an in-memory database. It does not start an iPerf3 service.

Expect Python, Chromium, Rust, Clippy and the native simulation to pass, followed by a normal debug build. Confirm the final `Linux checks passed` message before launching `CopperBench/desktop/src-tauri/target/debug/copperbench`. The script skips packaging. Check installers separately.

## Debian package smoke test

After the suite passes, build a debug package in a disposable Debian or Ubuntu guest with Xvfb, xauth, dbus-run-session, python3-gi and gir1.2-gtk-3.0 available. From the repository root run

```bash
(
  set -e
  (cd desktop && CI=true CARGO_BUILD_JOBS=1 npm run tauri build -- --debug --bundles deb)
  mkdir -p build
  cd build
  /usr/bin/python3 ../scripts/test-deb.py ../desktop/src-tauri/target/debug/bundle/deb/CopperBench_0.1.0_amd64.deb
)
```

Use only a trusted, freshly built package. The script extracts it without root, checks the launcher and attribution files, starts the binary under a private X display and checks for an empty SQLite history and a stable rendered dashboard. Screenshots stay under the working directory. If the same package is already installed in the guest, append `--installed` to compare both launches pixel for pixel. The script leaves system packages untouched. Record any dependency or rendering differences before testing a release build.

## What to record

Record the OS, architecture, WebKit version, build outcome, suite counts and any rendering differences at 840 × 660 and 1160 × 800. From a desktop session open the normal debug build, run a demo, restart the app and check that the row persists and the panel resets. Verify that no live test is offered for a virtual adapter. Use only invented labels in any screenshots.

### Linux socket preparation

The desktop test suite exercises route validation, binding to the selected device and source address, and checking both values afterward. The code is test-only. Normal checks use mock sockets or reject invalid routes before opening a socket.

On a Linux host where the current user may bind to the loopback device, run the additional kernel check from the repository root.

```sh
cargo test --locked --manifest-path desktop/src-tauri/Cargo.toml loopback_binding_readback -- --ignored
```

This binds an ephemeral UDP socket to the loopback interface and reads back its device, address and port. It does not send packets or change permissions. A pass covers the socket API only. Physical Ethernet testing is still required.

### Native ARM64 MCP check

To cross-compile from an Apple Silicon development Mac with rustup, run

```sh
rustup target add aarch64-unknown-linux-musl
cd mcp
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --target aarch64-unknown-linux-musl --release --locked
```

Verify the binary checksum before running it on the target. Use the [MCP instructions](../mcp/README.md) with the target binary. The server needs no open listening port or root privileges.
