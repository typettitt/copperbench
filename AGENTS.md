# Helping someone install CopperBench

Start with the user's goal. For a first look, launch the desktop demo. For a physical cable test, check the platform before installing anything. MCP is optional.

For [LAN-only operation](README.md#privacy-and-network-traffic), keep network details and results out of remote model prompts. Use the desktop app on its own or a fully local model and client. Package installation may require downloads. Live tests use private IPv4 on the directly attached Ethernet subnet. Leave IPv6 enabled if the host uses it.

## Check the environment

- Use the existing checkout when it contains `desktop/package.json`, `desktop/src-tauri/Cargo.toml` and `scripts/`. Otherwise follow the [quick start](README.md#quick-start) to get the source. Keep the checkout intact so Tauri can find the bundled scripts.
- Check `node --version`, `npm --version`, `rustc --version` and `cargo --version`. Use Node.js 24, stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for the host. On Windows, use `npm.cmd` in PowerShell.
- If a tool is missing, identify the specific prerequisite and install it within the user's requested scope. On macOS, try `source "$HOME/.cargo/env"` if rustup is installed but Cargo is missing from the shell.
- Check for an existing development server on port 1420. Reuse the user's running CopperBench session when possible. Leave unrelated processes alone.

## Launch and verify the demo

Run these commands from the repository root in a signed-in desktop session.

```sh
cd desktop
npm ci
npm run tauri dev
```

Keep the terminal running while the user tries the app. Look for the CopperBench window with **Demo adapter** selected. A Vite URL alone does not confirm that the native app opened.

For a walkthrough, choose **Full**, **Healthy connection** and **Run simulation**. A completed run adds a simulated result to **History**. Use the demo for an offline test. The initial build needs network access to download dependencies.

If the session is headless, run `npm run build` from `desktop` after `npm ci` to check the frontend. Report that the desktop window remains unverified.

## Choose the next step

For any physical test, leave **Run test** for the user. Verify the platform prerequisites first. Linux and Windows live tests are experimental. Physical validation covers one gigabit path. Quick requires a pingable gateway on the selected private IPv4 subnet. Full adds a [trusted wired iPerf3 peer](docs/PEER.md) and can saturate the LAN.

| User goal | What to do |
| --- | --- |
| Install a standalone Mac app | Follow [Build the macOS app](desktop/README.md#build-the-macos-app). Verify the signature and report the absolute app path. Check for an existing installation before copying. |
| Test a cable on a Mac | Follow [Test a cable](README.md#test-a-cable). Check Xcode Command Line Tools and the Mac iPerf3 client for Full. |
| Inspect or test on Linux | Select a supported wired adapter. For [live checks](docs/LINUX_TESTING.md#live-checks), check iproute2 and ICMP permissions. Full needs iPerf3 with `--bind-dev`. |
| Inspect or test on Windows 11 | Check [link status](docs/WINDOWS_TESTING.md#check-link-status). For [live checks](docs/WINDOWS_TESTING.md#live-checks), check Windows PowerShell and strong-host IPv4 operation. Full needs a trusted `iperf3.exe` on `PATH`. |
| Connect an agent | Use the [OpenCode simulation](mcp/README.md#try-a-simulation-in-opencode) for a demo or the [Mac peer workflow](mcp/README.md#prepare-a-peer-and-open-copperbench) for a user-approved Linux peer. Keep the profiles separate. |

When handing off, say what ran, what you verified and how to reopen the app. If a step failed, give the failing command and the first actionable error. Keep private addresses, keys and logs out of shared reports.
