#!/usr/bin/env bash
# Baja `livekit-server` para `tests/loopback.rs` (command-and-control-586):
# versión exacta y comprobada antes de ejecutarla. Lo usan `desktop.yml`
# (Linux) y `desktop-platforms.yml` (macOS y Windows).
#
#   voice/tests/fetch-livekit-server.sh <carpeta>
#
# Deja el binario en <carpeta> y, dentro de un workflow, pone en $GITHUB_ENV
# CAC_VOICE_LIVEKIT_SERVER (la ruta) y CAC_VOICE_SFU_URL, que es lo que hace
# que la prueba corra.
#
# Linux y Windows: el binario de la release oficial, contra la suma de su
# `checksums.txt`, copiada aquí (una suma bajada junto al binario no protege
# de nada). macOS: la release **no trae binario de darwin** (LiveKit lo reparte
# por Homebrew), así que se compila de la etiqueta, comprobando que apunta al
# commit fijado; las dependencias las comprueba el `go.sum` de esa etiqueta.
set -euo pipefail

VERSION=1.13.11
COMMIT=385aa40f9292fe1db8caad87301e4b285b7c198a
SHA256_LINUX_AMD64=1e9ee90ca301e1842b2887fc77cb122759756a9c8aeb4334ee91de3325ec43fb
SHA256_WINDOWS_AMD64=5d071ea43339f0140d24a66f0b2ff8a7bf6c4d0dceb19b30abca835670213667

dest=${1:?uso: $0 <carpeta>}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
base="https://github.com/livekit/livekit/releases/download/v$VERSION"

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

verify() {
  local file=$1 want=$2 got
  got=$(sha256 "$file")
  if [ "$got" != "$want" ]; then
    echo "$(basename "$file"): la suma no casa (esperada $want, bajada $got)" >&2
    exit 1
  fi
  echo "$(basename "$file"): suma comprobada"
}

case "$(uname -s)" in
  Linux)
    asset="livekit_${VERSION}_linux_amd64.tar.gz"
    curl -fsSL --retry 3 -o "$work/$asset" "$base/$asset"
    verify "$work/$asset" "$SHA256_LINUX_AMD64"
    tar -xzf "$work/$asset" -C "$work"
    install -m 755 "$work/livekit-server" "$dest/livekit-server"
    binary="$dest/livekit-server"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    asset="livekit_${VERSION}_windows_amd64.zip"
    curl -fsSL --retry 3 -o "$work/$asset" "$base/$asset"
    verify "$work/$asset" "$SHA256_WINDOWS_AMD64"
    if command -v unzip >/dev/null 2>&1; then
      unzip -q "$work/$asset" -d "$work"
    elif [ -x /c/Windows/System32/tar.exe ]; then
      /c/Windows/System32/tar.exe -xf "$(cygpath -w "$work/$asset")" -C "$(cygpath -w "$work")"
    else
      powershell.exe -NoProfile -Command "Expand-Archive -LiteralPath '$(cygpath -w "$work/$asset")' -DestinationPath '$(cygpath -w "$work")' -Force"
    fi
    cp "$work/livekit-server.exe" "$dest/livekit-server.exe"
    binary=$(cygpath -w "$dest/livekit-server.exe")
    ;;
  Darwin)
    git clone --quiet --depth 1 --branch "v$VERSION" https://github.com/livekit/livekit.git "$work/src"
    got=$(git -C "$work/src" rev-parse HEAD)
    if [ "$got" != "$COMMIT" ]; then
      echo "v$VERSION apunta a $got, no al commit fijado $COMMIT" >&2
      exit 1
    fi
    echo "v$VERSION: commit comprobado"
    (cd "$work/src" && go build -mod=readonly -o "$dest/livekit-server" ./cmd/server)
    binary="$dest/livekit-server"
    ;;
  *)
    echo "sistema sin livekit-server: $(uname -s)" >&2
    exit 1
    ;;
esac

"$binary" --version
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "CAC_VOICE_LIVEKIT_SERVER=$binary" >>"$GITHUB_ENV"
  echo "CAC_VOICE_SFU_URL=ws://127.0.0.1:7880" >>"$GITHUB_ENV"
fi
echo "$binary"
