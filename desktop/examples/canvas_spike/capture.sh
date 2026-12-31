#!/usr/bin/env bash
# Screenshots, a real-input check and the benchmark of the canvas spike, in the
# build box (Xvfb + lavapipe: CPU rendering, not what a GPU does).
#
#   scripts/remote.sh --out captures -- desktop/examples/canvas_spike/capture.sh [shots] [input] [bench] [memory]

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
[[ "${CAC_BOX:-}" == 1 ]] || { echo "capture: run it through scripts/remote.sh" >&2; exit 2; }
out="${CAC_OUT:?}"

(cd "$root/desktop" && cargo build --locked --release --example canvas_spike) >&2
binary="${CARGO_TARGET_DIR:-$root/desktop/target}/release/examples/canvas_spike"
cp "$binary" "$out/canvas_spike"
strip "$out/canvas_spike"

. "$root/scripts/xdisplay.sh"
display="$(free_display)"
work="$(mktemp -d)"
Xvfb "$display" -screen 0 1400x900x24 -nolisten tcp >/dev/null 2>&1 &
server=$!
app=""
stop_all() {
  [[ -z "$app" ]] || kill "$app" 2>/dev/null || true
  kill "$server" 2>/dev/null || true
  wait 2>/dev/null || true
  rm -rf "$work"
}
trap stop_all EXIT
export DISPLAY="$display" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json XDG_RUNTIME_DIR="$work"
unset WAYLAND_DISPLAY
chmod 700 "$work"
for _ in $(seq 50); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.2; done

start() {
  "$binary" --size 1400x900 "$@" >>"$out/app.log" 2>&1 &
  app=$!
  sleep 6
  kill -0 "$app" || { cat "$out/app.log" >&2; exit 1; }
}
stop() { kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; app=""; }
snap() {
  for _ in 1 2 3 4 5 6; do
    maim -u "$out/$1.png"
    python3 -I "$root/scripts/visual_pass_check.py" "$out/$1.png" && return 0
    sleep 2
  done
  echo "capture: $1 is still black" >&2
  return 1
}
shot() { local name="$1"; shift; start "$@"; snap "$name"; stop; }

for step in "$@"; do
  case "$step" in
    shots)
      for theme in dark light; do
        shot "200-fit-$theme" --theme "$theme"
        shot "200-z100-$theme" --theme "$theme" --zoom 1 --center 560,330
        shot "200-diagram-z100-$theme" --theme "$theme" --zoom 1 --center 640,-370
      done
      shot 200-z025-dark --zoom 0.25 --center 1800,800
      shot 200-z045-dark --zoom 0.45 --center 900,500
      shot 200-z200-dark --zoom 2 --center 360,240
      shot 200-z400-light --theme light --zoom 4 --center 200,160
      shot 200-diagram-z400-dark --zoom 4 --center 420,-370
      shot 200-diagram-z800-light --theme light --zoom 8 --center 300,-370
      for mode in shape glyphs stepped; do
        shot "200-mode-$mode" --mode "$mode" --theme light --zoom 0.87 --center 560,330
      done
      shot 1000-fit-dark --board 1000
      shot 1000-z050-light --board 1000 --theme light --zoom 0.5 --center 1500,900
      ;;
    input)
      start --zoom 1 --center 560,330
      snap input-0-start
      xdotool mousemove 700 450 mousedown 1
      for i in $(seq 1 10); do xdotool mousemove $((700 - i * 30)) $((450 - i * 15)); sleep 0.05; done
      xdotool mouseup 1
      sleep 1
      snap input-1-dragged
      xdotool mousemove 350 250
      for _ in 1 2 3 4; do xdotool keydown ctrl click 4 keyup ctrl; sleep 0.2; done
      sleep 1
      snap input-2-ctrl-wheel-in
      for _ in 1 2 3 4 5; do xdotool click 5; sleep 0.1; done
      sleep 1
      snap input-3-wheel-pan
      xdotool key minus minus minus
      sleep 1
      snap input-4-key-minus
      xdotool key 0
      sleep 1
      snap input-5-key-fit
      xdotool key t
      sleep 2
      snap input-6-key-theme
      stop
      ;;
    bench)
      for board in 200 1000; do
        for mode in shape glyphs stepped; do
          echo "== board $board, text mode $mode"
          timeout 900 "$binary" --size 1400x900 --board "$board" --mode "$mode" --bench --frames 120 2>&1
          echo
        done
      done | tee "$out/bench.txt"
      { nproc; lscpu | grep 'Model name'; cat /proc/loadavg; } | tee "$out/host.txt"
      ;;
    memory)
      for mode in shape glyphs stepped; do
        echo "== 200 boxes, 8 zoom sweeps, text mode $mode"
        timeout 900 "$binary" --size 1400x900 --board 200 --mode "$mode" --sweeps 8 --frames 120 2>&1 | grep -E '^\||^RSS|^window|^device'
        echo
      done | tee "$out/memory.txt"
      ;;
    *) echo "capture: unknown step $step" >&2; exit 2 ;;
  esac
done
