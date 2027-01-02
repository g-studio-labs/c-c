#!/usr/bin/env bash
# Puts in a folder the tools that turn the compiled core into the package of
# the web app, each checked against its sum. The same for the image
# (`app/web/Dockerfile`), the CI (`app.yml`) and a laptop.
#
#   install-tools.sh <folder>
#
# wasm-bindgen has to be exactly the version of Cargo.lock: with another one
# the package does not bind. When either goes up, so does its sum, which is
# published in the release next to the file.
set -euo pipefail
into="${1:?where to}"
mkdir -p "$into"
into="$(cd "$into" && pwd)"
cd "$(dirname "$0")"
[[ "$(uname -sm)" == "Linux x86_64" ]] || { echo "install-tools.sh: only for Linux x86_64" >&2; exit 1; }

BINDGEN_VERSION="$(grep -A1 'name = "wasm-bindgen"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')"
BINDGEN_SHA256=9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f
BINARYEN_VERSION=version_134.a
BINARYEN_SHA256=1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fetch() {
  curl -fsSL --retry 3 -o "$work/$2.tar.gz" "$1"
  echo "$3  $work/$2.tar.gz" | sha256sum --check --quiet
  mkdir "$work/$2"
  tar xzf "$work/$2.tar.gz" -C "$work/$2" --strip-components=1
}

fetch "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$BINDGEN_VERSION/wasm-bindgen-$BINDGEN_VERSION-x86_64-unknown-linux-musl.tar.gz" bindgen "$BINDGEN_SHA256"
fetch "https://github.com/WebAssembly/binaryen/releases/download/$BINARYEN_VERSION/binaryen-$BINARYEN_VERSION-x86_64-linux.tar.gz" binaryen "$BINARYEN_SHA256"

install -m 755 "$work/bindgen/wasm-bindgen" "$work/bindgen/wasm-bindgen-test-runner" "$work/binaryen/bin/wasm-opt" "$into/"
"$into/wasm-bindgen" --version
"$into/wasm-opt" --version
