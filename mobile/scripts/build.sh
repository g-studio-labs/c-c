#!/usr/bin/env bash
# Runs inside the build box: the .so for each Android ABI and the Kotlin and
# Swift bindings, all into $CAC_OUT. From the repository root:
#   scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh
# Which parts: `bindings`, `arm64-v8a`, `x86_64`. All of them by default.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/box-env.sh
out="${CAC_OUT:?run it through scripts/remote.sh --out}"
# Absoluta: cc-rs corre el compilador desde la carpeta de cada dependencia.
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
parts=("$@")
[[ ${#parts[@]} -gt 0 ]] || parts=(bindings arm64-v8a x86_64)

bindings() {
  # From an unstripped library: the generator reads the metadata UniFFI leaves
  # in its symbols, and `strip` takes them.
  cargo build --locked --features bindgen --lib --bin uniffi-bindgen
  for language in kotlin swift; do
    "$target_dir/debug/uniffi-bindgen" generate --library "$target_dir/debug/libcac_mobile.so" \
      --language "$language" --no-format --out-dir "$out/$language"
  done
  # El mismo parche que usa la Mac (`ios/scripts/build-core.sh`).
  python3 -I scripts/patch_swift.py "$out/swift/cac_mobile.swift"
  # Inside `InboxTarget` the variant `Conversation` hides the type of the same
  # name, and UniFFI 0.29 does not qualify it. Fails if the shape ever changes.
  python3 -I - "$out/kotlin/uniffi/cac_core/cac_core.kt" <<'PY'
import sys
path, before = sys.argv[1], "val `conversation`: Conversation) : InboxTarget()"
text = open(path, encoding="utf-8").read()
assert text.count(before) == 1, "InboxTarget.Conversation is generated differently now"
open(path, "w", encoding="utf-8").write(text.replace(before, before.replace(": Conversation)", ": uniffi.cac_core.Conversation)")))
PY
}

android() {
  local abi="$1" triple="$2"
  local env_triple="${triple//-/_}"
  local clang="$NDK_HOME/bin/clang" flags="--target=${triple}${MIN_SDK}"
  local wrapper="$target_dir/$triple/cac-clang"
  mkdir -p "$(dirname "$wrapper")"
  printf '#!/bin/sh\nexec "%s" %s "$@"\n' "$clang" "$flags" >"$wrapper"
  chmod +x "$wrapper"
  env "CC_$env_triple=$wrapper" "AR_$env_triple=$NDK_HOME/bin/llvm-ar" \
    "CARGO_TARGET_$(tr '[:lower:]' '[:upper:]' <<<"$env_triple")_LINKER=$wrapper" \
    cargo build --locked --release --lib --target "$triple"
  mkdir -p "$out/jniLibs/$abi"
  cp "$target_dir/$triple/release/libcac_mobile.so" "$out/jniLibs/$abi/"
}

for part in "${parts[@]}"; do
  case "$part" in
    bindings) bindings ;;
    arm64-v8a) android arm64-v8a aarch64-linux-android ;;
    x86_64) android x86_64 x86_64-linux-android ;;
    *) echo "build.sh: unknown part «$part»" >&2; exit 2 ;;
  esac
done
