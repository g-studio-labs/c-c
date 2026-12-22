#!/usr/bin/env bash
# The browser tests: `browser.rs` inside a headless Chrome and `tabs.mjs` with
# two real tabs on `pkg/`. Starts the made-up server and stops it.
#
#   run-tests.sh                     compiles (`cargo test`) and runs
#   run-tests.sh path/browser.wasm   runs that one: compiled on the build box
#
# Needs node, chromedriver, wasm-bindgen-test-runner and a built `pkg/`.
set -euo pipefail
cd "$(dirname "$0")"
PATH="$PWD/tools:$PATH"
export CAC_FAKE_PORT="${CAC_FAKE_PORT:-17725}"
export CAC_FAKE_SERVER="http://127.0.0.1:$CAC_FAKE_PORT"
driver_port="$((CAC_FAKE_PORT + 1))"
export CHROMEDRIVER_URL="http://127.0.0.1:$driver_port"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT

answers() { for _ in $(seq 100); do curl -s -o /dev/null "$1" && return; sleep 0.1; done; echo "run-tests.sh: nothing at $1" >&2; exit 1; }

node tests/server.mjs & pids+=($!)
answers "$CAC_FAKE_SERVER/up/_stats"

export WASM_BINDGEN_TEST_TIMEOUT=60
if [[ $# -gt 0 ]]; then
  wasm-bindgen-test-runner "$1"
else
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner cargo test --locked --target wasm32-unknown-unknown --test browser
fi

chromedriver --port="$driver_port" --silent & pids+=($!)
answers "$CHROMEDRIVER_URL/status"
node tests/tabs.mjs
