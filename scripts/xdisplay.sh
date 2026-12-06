# Sourced by visual-pass.sh: picks a free X display and clears stale locks.
# An Xvfb killed with KILL leaves /tmp/.X<n>-lock behind (its first line is the
# owner's pid); without this, each one used up one of the five displays for good.
# X_LOCK_DIR is only for the tests.

free_display() {
  local dir="${X_LOCK_DIR:-/tmp}" n lock pid
  for n in 99 98 97 96 95; do
    lock="$dir/.X$n-lock"
    if [[ -e "$lock" ]]; then
      pid="$(tr -dc '0-9' <"$lock" 2>/dev/null | head -c 10)"
      # Alive owner (kill -0 also succeeds on EPERM-less same-user pids; a
      # foreign live pid fails it, so check /proc as well): leave it alone.
      if [[ -n "$pid" ]] && { kill -0 "$pid" 2>/dev/null || [[ -d "/proc/$pid" ]]; }; then continue; fi
      rm -f "$lock" "$dir/.X11-unix/X$n" 2>/dev/null || continue
    fi
    echo ":$n"; return 0
  done
  return 1
}
