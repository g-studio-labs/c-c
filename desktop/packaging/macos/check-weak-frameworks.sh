#!/usr/bin/env bash
# Falla si un binario enlaza en FUERTE (`LC_LOAD_DYLIB`) un framework de un
# macOS posterior al mínimo (12.0): la app no arrancaría en esa versión. En
# débil (`LC_LOAD_WEAK_DYLIB`) no importa: dyld lo deja en blanco si no está.
# ScreenCaptureKit (12.3), que libwebrtc usa para la pantalla, va en débil.
#
# Uso: check-weak-frameworks.sh <binario>...
set -euo pipefail

NEWER_THAN_12_0='ScreenCaptureKit|ExtensionKit|SharedWithYou|SensitiveContentAnalysis'

for bin in "$@"; do
  strong="$(otool -l "$bin" | awk '/cmd LC_LOAD_DYLIB/ {s=1; next} /^ *cmd / {s=0} s && /^ *name / {print $2}')"
  echo "$bin: $(printf '%s\n' "$strong" | grep -c .) bibliotecas en fuerte; se busca: $NEWER_THAN_12_0"
  if hit="$(printf '%s\n' "$strong" | grep -E "/($NEWER_THAN_12_0)\.framework/")"; then
    echo "::error::$bin enlaza en fuerte un framework posterior a macOS 12.0: $hit"
    exit 1
  fi
done
