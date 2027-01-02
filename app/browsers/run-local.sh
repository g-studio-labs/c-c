#!/usr/bin/env bash
# The journey on the browsers of a Playwright version, in its official image:
# nothing is installed on the machine. It runs here and not in the CI.
#
#   run-local.sh <playwright version> <browser>... [-- <flags of journey.mjs>]
#   run-local.sh 1.66.1 firefox webkit                 today's
#   run-local.sh 1.40.1 webkit                         17.4, the oldest that works
#   run-local.sh 1.32.3 webkit -- --expect public-only 16.4
#   run-local.sh 1.25.2 webkit -- --expect nothing     16.0
#
# Needs docker and a built `dist-web` (see `docs/web-browsers.md`).
set -euo pipefail
cd "$(dirname "$0")/.."
version="${1:?which Playwright}"; shift
browsers=()
while [[ $# -gt 0 && "$1" != -- ]]; do browsers+=("$1"); shift; done
[[ "${1:-}" == -- ]] && shift
case "$version" in 1.2[0-9].*) system=focal ;; 1.3* | 1.4[0-5].*) system=jammy ;; *) system=noble ;; esac
mkdir -p browser-results
# An old image has an old node: today's comes from its own image.
node_image=node:24-bookworm-slim
docker create --name "cac-node-$$" "$node_image" >/dev/null
trap 'docker rm -f "cac-node-$$" >/dev/null' EXIT
tools="$(mktemp -d)"
docker cp -q "cac-node-$$:/usr/local/bin/node" "$tools/node"
trap 'docker rm -f "cac-node-$$" >/dev/null; rm -rf "$tools"' EXIT
docker run --rm --init --ipc=host --user "$(id -u):$(id -g)" -e HOME=/tmp \
  -v "$PWD:/app:ro" -v "$PWD/browser-results:/out" -v "$tools:/node24:ro" -w /app \
  "mcr.microsoft.com/playwright:v$version-$system" bash -c '
    set -e
    npm install --silent --no-audit --no-fund --prefix /tmp/pw "playwright@$0" >/dev/null
    status=0
    browsers="$1"; shift
    for browser in $browsers; do
      timeout 90 /node24/node browsers/journey.mjs --browser "$browser" --out "/out/$browser-$0" --playwright /tmp/pw/node_modules/playwright/index.js "$@" > "/tmp/$browser.log" 2>&1 &
      echo "$browser $!" >> /tmp/running
    done
    while read -r browser pid; do
      wait "$pid" || status=1
      cat "/tmp/$browser.log"
    done < /tmp/running
    exit $status' "$version" "${browsers[*]}" "$@"
