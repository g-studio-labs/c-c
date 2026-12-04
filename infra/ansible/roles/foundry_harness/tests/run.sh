#!/usr/bin/env bash
# Runs every Python test of the role. TMPDIR stays inside the checkout.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
export TMPDIR=${TMPDIR_FOR_TESTS:-$here/../../../../.tmp}
mkdir -p "$TMPDIR"
cd "$here/files"
python3 -W error::ResourceWarning -m unittest discover -s . -p '*_test.py' "$@" 2>&1 | grep -v ' -> '
exit "${PIPESTATUS[0]}"
