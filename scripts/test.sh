#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-all}" in
    all)
        python3 -m unittest discover -s tests
        python3 -m unittest discover -s tests/e2e -v
        ./scripts/build.sh
        ;;
    cli|dashboard)
        python3 -m unittest discover -s tests/e2e -p "test_$1.py" -v
        ;;
    *) echo "Usage: $0 [all|cli|dashboard]" >&2; exit 2 ;;
esac
