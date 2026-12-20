#!/bin/bash
# Local macOS development only. Do not use this signature for distribution.
set -euo pipefail
cd "$(dirname "$0")/../desktop"
if [[ "$(uname -s)" != Darwin ]]; then
    echo "This development bundle requires macOS." >&2
    exit 1
fi
npm run tauri build -- --debug --bundles app
app="src-tauri/target/debug/bundle/macos/CopperBench.app"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
printf 'Verified %s/%s\n' "$PWD" "$app"
