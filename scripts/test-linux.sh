#!/usr/bin/env bash
# Run as an ordinary user in a disposable Linux desktop or Xvfb session.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Linux ]] || { echo "This test targets Linux." >&2; exit 1; }
if [[ -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
    echo "A desktop session is required. Try xvfb-run -a ./scripts/test-linux.sh" >&2
    exit 1
fi
export CI=true
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
python3 -m unittest discover -s tests
cd desktop
npm ci
npm run build
npx playwright install chromium
npm test
(
    cd src-tauri
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
)
npm run smoke
# Rebuild without the test driver for manual inspection.
npm run tauri build -- --debug --no-bundle
printf 'Linux checks passed. Launch %s/src-tauri/target/debug/copperbench to inspect the dashboard.\n' "$PWD"
