#!/usr/bin/env bash
# Looks at the native app by eye, in the build box: Xvfb, a fake backend with a
# session and seeded data (`desktop/examples/visual_server.rs`), and this tree's
# `cac-desktop` pointed at it. One launch and one PNG per screen, in $CAC_OUT.
#
#   scripts/remote.sh --out captures -- scripts/visual-pass.sh requests organization
#   scripts/visual-pass.sh --list
#
# Fails, before building anything, if a screen does not exist; and fails if a
# capture is black (lavapipe starts by presenting black frames: it is retried,
# and only a frame still black after the wait is a failure). Everything it
# starts is stopped by PID on the way out. See command-and-control-612.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/.." && pwd)"

# screen name -> the cac:// link the app is launched with ("-" is its landing screen)
declare -A LINKS=(
  [my-work]="-"
  [requests]="cac://requests"
  [organization]="cac://organization"
  [task]="cac://tasks?task=t1"
)

if [[ "${1:-}" == --list ]]; then
  printf '%s\n' "${!LINKS[@]}" | sort
  exit 0
fi
if [[ $# -eq 0 ]]; then
  echo "visual-pass: name the screens to capture ($(printf '%s\n' "${!LINKS[@]}" | sort | paste -sd' '))" >&2
  exit 2
fi
for screen in "$@"; do
  if [[ -z "${LINKS[$screen]:-}" ]]; then
    echo "visual-pass: no such screen «$screen» (there are: $(printf '%s\n' "${!LINKS[@]}" | sort | paste -sd' '))" >&2
    exit 2
  fi
done

# The native app is never built on jose's machine (CLAUDE.md): only in the box.
if [[ "$PWD" != /work/* ]]; then
  echo "visual-pass: run it in the build box: scripts/remote.sh --out captures -- scripts/visual-pass.sh <screens>" >&2
  exit 2
fi

out="${CAC_OUT:?visual-pass: CAC_OUT is not set (run it through scripts/remote.sh --out)}"
mkdir -p "$out"
work="$(mktemp -d)"
pids=()
stop_all() {
  local pid
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  rm -rf "$work"
}
trap stop_all EXIT
trap 'exit 130' INT TERM

target="${CARGO_TARGET_DIR:-$root/target}"
(cd "$root/desktop" && cargo build --locked --bin cac-desktop --example visual_server) >&2

# A free display: another worktree's pass may hold :99.
display=""
for n in 99 98 97 96 95; do
  if [[ ! -e "/tmp/.X$n-lock" ]]; then display=":$n"; break; fi
done
[[ -n "$display" ]] || { echo "visual-pass: no free X display" >&2; exit 1; }
Xvfb "$display" -screen 0 1400x900x24 -nolisten tcp &
pids+=("$!")
for _ in $(seq 50); do
  DISPLAY="$display" xdotool getdisplaygeometry >/dev/null 2>&1 && break
  sleep 0.2
done

port=$((20000 + RANDOM % 20000))
"$target/debug/examples/visual_server" "$port" >"$work/server.log" 2>&1 &
pids+=("$!")
for _ in $(seq 50); do
  grep -q listening "$work/server.log" 2>/dev/null && break
  sleep 0.2
done
grep -q listening "$work/server.log" || { cat "$work/server.log" >&2; echo "visual-pass: the fake backend did not start" >&2; exit 1; }

capture() {
  local screen="$1" link="${LINKS[$1]}" data="$work/data-$1"
  mkdir -p "$data/cac-desktop" "$work/run-$1"
  chmod 700 "$work/run-$1"
  printf '%s' '{"session":{"id":"u1","username":"ana","name":"Ana Ruiz"},"accessToken":"access","refreshToken":"refresh"}' >"$data/cac-desktop/session.json"
  local args=()
  [[ "$link" == "-" ]] || args=("$link")
  env -u WAYLAND_DISPLAY DISPLAY="$display" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
    XDG_DATA_HOME="$data" XDG_RUNTIME_DIR="$work/run-$1" XDG_CACHE_HOME="$work/cache-$1" XDG_STATE_HOME="$work/state-$1" \
    CAC_API_URL="http://127.0.0.1:$port" CAC_DESKTOP_NO_UPDATE_CHECK=1 LANG=es_MX.UTF-8 \
    "$target/debug/cac-desktop" "${args[@]}" >"$work/app-$1.log" 2>&1 &
  local app=$!
  pids+=("$app")
  local png="$out/$screen.png" tries=0
  # Time for the data to arrive and for lavapipe to stop presenting black.
  sleep 8
  while :; do
    kill -0 "$app" 2>/dev/null || { tail -20 "$work/app-$screen.log" >&2; echo "visual-pass: cac-desktop died before «$screen» was captured" >&2; return 1; }
    DISPLAY="$display" maim "$png" && python3 -I "$here/visual_pass_check.py" "$png" && break
    tries=$((tries + 1))
    if [[ $tries -ge 10 ]]; then
      echo "visual-pass: «$screen» is still black after $((8 + tries * 3)) s" >&2
      return 1
    fi
    sleep 3
  done
  echo "visual-pass: $png"
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
}

failed=0
for screen in "$@"; do
  capture "$screen" || failed=1
done
exit "$failed"
