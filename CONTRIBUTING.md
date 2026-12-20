# Contributing to CopperBench

Use a GitHub issue to describe the observed behavior, expected result, platform and steps to reproduce. For a proposed fix, include a regression test and the checks you ran. Keep each change focused on a single behavior.

To run the app, follow the [quick start](README.md#quick-start). For platform checks, see the [Linux suite](docs/LINUX_TESTING.md#run-the-linux-test-suite), [Windows suite](docs/WINDOWS_TESTING.md#run-the-windows-test-suite) or [Mac CLI and SwiftUI tests](tests/e2e/README.md).

## Check a change

Use Node 24, current stable Rust with rustfmt and Clippy, and the [Tauri desktop prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system. Install Chrome for local browser tests and close the development server to free port 1420. Start at the repository root.

```sh
cd desktop
npm ci
npm run build
npm test
npm run smoke
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The browser suite uses installed Chrome locally and Playwright Chromium in CI. The native smoke test builds a hidden test window with isolated, in-memory history. It runs a simulated Full transfer, cancels during download, repeats successfully, runs Quick and selects the older result. Use a logged-in desktop for this check. Build a fresh normal app after testing. Never distribute smoke builds.

On macOS run `./scripts/test.sh` from the repository root for the SwiftUI and CLI tests. See the [end-to-end guide](tests/e2e/README.md). The Linux checks cover Python unit tests, the React build and browser suite, and Rust checks. Native builds and physical adapter checks remain separate.

## Review criteria

- Keep the meaning of missing, zero and failed measurements distinct. Update [portable rate cases](tests/e2e/rates.json) and both engines together when changing scoring.
- Verify traffic uses the selected wired interface through cancellation, disconnect and route changes. Record any untested path in the merge request.
- Include minimum-size and default-size screenshots for UI changes. Check keyboard focus, reduced motion, long labels and an empty history.
- Use invented addresses, labels and timings. Recreate the shape of a system response in the test doubles. Never commit real logs, captures, addresses, adapter identifiers or location data.
- Explain new dependencies and their licenses. Preserve the [license](LICENSE) and [attribution](NOTICE). Report suspected vulnerabilities privately to a maintainer. Keep credentials and network details out of public issues.
