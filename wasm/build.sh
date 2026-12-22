#!/usr/bin/env bash
# Builds the package the web app imports, in `wasm/pkg`: the .wasm, its
# JavaScript and its TypeScript types.
#
#   build.sh            compile, then bind
#   build.sh --bind     only bind: the .wasm came from somewhere else (the
#                       build box, which has no wasm-bindgen)
#
# Needs `wasm-bindgen` in the exact version of Cargo.lock. `wasm-opt`
# (binaryen) is used if it is there; the release needs it.
set -euo pipefail
cd "$(dirname "$0")"
built="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/cac_web.wasm"
input="${CAC_WASM:-$built}"
[[ "${1:-}" == --bind ]] || cargo build --locked --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg --out-name cac_web "$input"
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
    --enable-reference-types --enable-multivalue -o pkg/cac_web_bg.opt.wasm pkg/cac_web_bg.wasm
  mv pkg/cac_web_bg.opt.wasm pkg/cac_web_bg.wasm
else
  echo "build.sh: no wasm-opt, the file is bigger than it should be" >&2
fi
wc -c pkg/cac_web_bg.wasm
