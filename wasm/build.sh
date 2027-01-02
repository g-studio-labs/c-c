#!/usr/bin/env bash
# Builds the package the web app imports, in `wasm/pkg`: the .wasm, its
# JavaScript and its TypeScript types.
#
#   build.sh            compile, then bind
#   build.sh --box      compile on the build box and bind here, for whoever
#                       does not compile Rust on their machine
#   build.sh --bind     only bind: the .wasm is at $CAC_WASM
#
# Needs `wasm-bindgen` in the exact version of Cargo.lock and `wasm-opt`:
# `install-tools.sh` brings both. They are looked for in `wasm/tools` too.
#
# The types are also kept in the app, in the repo, so that it type-checks
# without compiling any Rust. When they change they are committed; the CI
# compares them.
set -euo pipefail
cd "$(dirname "$0")"
PATH="$PWD/tools:$PATH"
built="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/cac_web.wasm"
input="${CAC_WASM:-$built}"
types=../app/src/lib/core

for tool in wasm-bindgen wasm-opt; do
  command -v "$tool" >/dev/null || { echo "build.sh: no $tool; run wasm/install-tools.sh wasm/tools" >&2; exit 1; }
done

case "${1:-}" in
  --bind) ;;
  --box)
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    # The toolchain of the box has no wasm target, and is read-only.
    ../scripts/remote.sh --out "$out" -- bash -c '
      if [[ -d /work/rustup-714 ]]; then export RUSTUP_HOME=/work/rustup-714 RUSTUP_TOOLCHAIN=1.100.0; fi
      cargo build --locked --release --lib --target wasm32-unknown-unknown &&
        cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/cac_web.wasm" "$CAC_OUT/"'
    input="$out/cac_web.wasm"
    ;;
  "") cargo build --locked --release --lib --target wasm32-unknown-unknown ;;
  *) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac

wasm-bindgen --target web --out-dir pkg --out-name cac_web "$input"
wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
  --enable-reference-types --enable-multivalue -o pkg/cac_web_bg.opt.wasm pkg/cac_web_bg.wasm
mv pkg/cac_web_bg.opt.wasm pkg/cac_web_bg.wasm
# Without the hash of each crate in the names of the glue: it changes with the
# compiler, so the copy of whoever builds with another one never matched the CI's.
if [[ -d "$types" ]]; then sed -E 's/_[0-9a-f]{10,16}_/_/g' pkg/cac_web.d.ts >"$types/cac_web.d.ts"; fi
wc -c pkg/cac_web_bg.wasm
