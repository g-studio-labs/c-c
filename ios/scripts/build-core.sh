#!/usr/bin/env bash
# The Rust side of the app, on a Mac: Swift bindings, CacMobile.xcframework and
# the palette, all into mobile/generated (ignored by git). From anywhere:
#   ios/scripts/build-core.sh              # device and simulator
#   ios/scripts/build-core.sh simulator    # only one of them, half the time
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

command -v rustup >/dev/null || {
  echo "build-core.sh: rustup is not in the PATH (with Homebrew: /opt/homebrew/opt/rustup/bin)" >&2
  exit 1
}
# La versión de Rust se dice en un solo sitio, el de la caja.
CAC_RUSTUP_HOME="$(rustup show home)"
source "$root/mobile/scripts/box-env.sh"

places=("$@")
[[ ${#places[@]} -gt 0 ]] || places=(device simulator)
triples=()
for place in "${places[@]}"; do
  case "$place" in
    device) triples+=(aarch64-apple-ios) ;;
    simulator) triples+=(aarch64-apple-ios-sim) ;;
    *) echo "build-core.sh: unknown place «${place}»" >&2; exit 2 ;;
  esac
done

cd "$root/mobile"
target_dir="${CARGO_TARGET_DIR:-target}"
out=generated

# De una biblioteca sin `strip`: el generador lee los metadatos en sus símbolos.
cargo build --locked --features bindgen --lib --bin uniffi-bindgen
rm -rf "$out/swift" "$out/headers" "$out/CacMobile.xcframework"
"$target_dir/debug/uniffi-bindgen" generate --library "$target_dir/debug/libcac_mobile.dylib" \
  --language swift --no-format --out-dir "$out/swift"
python3 -I "$root/mobile/scripts/patch_swift.py" "$out/swift/cac_mobile.swift"

mkdir -p "$out/headers"
cp "$out"/swift/*.h "$out/headers/"
cat "$out"/swift/*.modulemap >"$out/headers/module.modulemap"

# Los mensajes de los fallos llevan la ruta de cada fichero, y con ella la
# carpeta de quien compila.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$root=cac"$'\x1f'"--remap-path-prefix=$HOME=~"
export CFLAGS="-ffile-prefix-map=$HOME=~"
libraries=()
for triple in "${triples[@]}"; do
  rustup target add "$triple"
  # El mismo mínimo que la app: sin él, el C de las dependencias sale para el del SDK.
  IPHONEOS_DEPLOYMENT_TARGET=18.0 cargo build --locked --release --lib --target "$triple"
  libraries+=(-library "$target_dir/$triple/release/libcac_mobile.a" -headers "$out/headers")
done
xcodebuild -create-xcframework "${libraries[@]}" -output "$out/CacMobile.xcframework"

python3 -I "$root/ios/scripts/palette.py" "$root/app/src/index.css" "$out/swift/Palette.swift"
