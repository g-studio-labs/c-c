#!/usr/bin/env bash
# Looks at the native app by eye, in the build box: Xvfb, a fake backend with a
# session and seeded data (`desktop/examples/visual_server.rs`), and this tree's
# `cac-desktop` pointed at it. One launch and one PNG per screen, in $CAC_OUT.
#
#   scripts/remote.sh --out captures -- scripts/visual-pass.sh requests organization
#   CAC_VISUAL_THEME=light scripts/remote.sh --out captures -- scripts/visual-pass.sh task   # light theme (dark is the default)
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
  [authority]="cac://organization?tab=authority"
  [task]="cac://tasks?task=7b1f3c2e-5a4d-4e8b-9c6a-1d2e3f4a5b6c"
  [goals-list]="cac://goals"
  [goals]="cac://goals?goal=3c9e5a7d-1f2b-4c8e-8a6d-9b4f2e1d7c35"
  [doc]="cac://tasks?doc=space:a"
  [doc-page]="cac://tasks?doc=space:a&page=pg1"
  [task-links]="cac://tasks?task=11111111-2222-4333-8444-555555555555"
  [task-links-inherited]="cac://tasks?task=22222222-3333-4444-8555-666666666666"
  [task-links-missing]="cac://tasks?task=33333333-4444-4555-8666-777777777777"
  [group]="cac://dm?c=g1"
  [group-sheet]="cac://dm?c=g1"
  [group-leave]="cac://dm?c=g1"
  [group-new]="cac://dm?c=g1"
  [group-closed]="cac://dm?c=g9"
  [group-notice]="cac://dm?c=g1"
)
# Screens no link reaches: what is clicked (x,y in the window) or typed once
# the linked one is up.
declare -A STEPS=(
  [group-sheet]="click:481,71"
  [group-leave]="click:481,71;click:512,486"
  [group-new]="click:119,495;type:Launch crew;click:550,327;type:luis;key:Return;type:bea;key:Return"
  # A change refused once its sheet was closed.
  [group-notice]="click:481,71;click:645,305;key:Return;key:Escape;key:Escape;wait:6"
)
# Screens whose session is a superadmin's: the review's verdicts (sign, request
# changes) are only offered to one (command-and-control-616).
declare -A SUPERADMIN=(
  [doc]=1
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
# remote.sh says it: where the box runs this, CAC_BOX=1. Where the path is /work is not a fact about the box.
if [[ "${CAC_BOX:-}" != 1 ]]; then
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
# shellcheck source=xdisplay.sh
. "$here/xdisplay.sh"
display="$(free_display)" || display=""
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

# The app's window is the biggest one it owns: the capture is that rectangle, so the black of the screen around it is not in the picture.
window_of() {
  local wid best="" area top=0 w h
  for wid in $(DISPLAY="$display" xdotool search --pid "$1" 2>/dev/null); do
    read -r w h < <(DISPLAY="$display" xdotool getwindowgeometry --shell "$wid" 2>/dev/null | sed -n 's/^WIDTH=//p;s/^HEIGHT=//p' | paste -sd' ') || continue
    area=$(( ${w:-0} * ${h:-0} ))
    if (( area > top )); then top=$area; best=$wid; fi
  done
  printf '%s' "$best"
}

capture() {
  local screen="$1" link="${LINKS[$1]}" data="$work/data-$1"
  mkdir -p "$data/cac-desktop" "$work/run-$1"
  chmod 700 "$work/run-$1"
  local super=""
  [[ -n "${SUPERADMIN[$1]:-}" ]] && super=',"superadmin":true'
  printf '%s' '{"session":{"id":"u1","username":"ana","name":"Ana Ruiz"'"$super"'},"accessToken":"access","refreshToken":"refresh"}' >"$data/cac-desktop/session.json"
  # The theme is a saved preference like any other: pre-seeding it is the whole switch, and the app's own code is untouched.
  [[ "${CAC_VISUAL_THEME:-}" == light ]] && printf '"light"' >"$data/cac-desktop/theme.json"
  local mark
  mark="$(wc -l <"$work/server.log")"
  local args=()
  [[ "$link" == "-" ]] || args=("$link")
  env -u WAYLAND_DISPLAY DISPLAY="$display" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
    XDG_DATA_HOME="$data" XDG_RUNTIME_DIR="$work/run-$1" XDG_CACHE_HOME="$work/cache-$1" XDG_STATE_HOME="$work/state-$1" \
    CAC_API_URL="http://127.0.0.1:$port" CAC_DESKTOP_NO_UPDATE_CHECK=1 LANG=es_MX.UTF-8 \
    "$target/debug/cac-desktop" "${args[@]}" >"$work/app-$1.log" 2>&1 &
  local app=$!
  pids+=("$app")
  local png="$out/$screen.png" tries=0 wid
  # Time for the data to arrive and for lavapipe to stop presenting black.
  sleep 8
  while :; do
    kill -0 "$app" 2>/dev/null || { tail -20 "$work/app-$screen.log" >&2; echo "visual-pass: cac-desktop died before «$screen» was captured" >&2; return 1; }
    wid="$(window_of "$app")"
    DISPLAY="$display" maim -u ${wid:+-i "$wid"} "$png" && python3 -I "$here/visual_pass_check.py" "$png" && break
    tries=$((tries + 1))
    if [[ $tries -ge 10 ]]; then
      echo "visual-pass: «$screen» is still black after $((8 + tries * 3)) s" >&2
      return 1
    fi
    sleep 3
  done
  if [[ -n "${STEPS[$screen]:-}" ]]; then
    local steps step
    IFS=';' read -ra steps <<<"${STEPS[$screen]}"
    for step in "${steps[@]}"; do
      case "$step" in
        click:*)
          step="${step#click:}"
          DISPLAY="$display" xdotool mousemove ${wid:+--window "$wid"} "${step%,*}" "${step#*,}" sleep 0.3 click 1
          ;;
        type:*) DISPLAY="$display" xdotool type --delay 60 "${step#type:}" ;;
        key:*) DISPLAY="$display" xdotool key "${step#key:}" ;;
        wait:*) sleep "${step#wait:}" ;;
      esac
      sleep 2
    done
    DISPLAY="$display" maim -u ${wid:+-i "$wid"} "$png"
    python3 -I "$here/visual_pass_check.py" "$png"
  fi
  echo "visual-pass: $png"
  local unmatched
  unmatched="$(tail -n +"$((mark + 1))" "$work/server.log" | grep '^unmatched ' | sort -u || true)"
  if [[ -n "$unmatched" ]]; then
    echo "visual-pass: «$screen» asked for what the fake backend does not serve:" >&2
    sed 's/^unmatched /  /' <<<"$unmatched" >&2
  fi
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
}

failed=0
for screen in "$@"; do
  capture "$screen" || failed=1
done
# Two screens that came out the same picture is a screen that did not open.
if [[ $# -gt 1 && "$failed" -eq 0 ]]; then
  pngs=()
  for screen in "$@"; do pngs+=("$out/$screen.png"); done
  python3 -I "$here/visual_pass_check.py" --distinct "${pngs[@]}" || failed=1
fi
exit "$failed"
