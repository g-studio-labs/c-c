#!/usr/bin/env bash
# Runs only the tests affected by changed files.
# Native Rust crates (`core/`, `desktop/`, `mcp/`, `ops/`, `voice/`, `diagram/`) always run in
# the gstd build box (`rust-box`). When the build box is active/available, `backend/` (Go +
# ephemeral in-memory Postgres) and `app/` (`tsc` + `eslint` + `vitest` under TZ=America/Mexico_City)
# also run in the build box instead of the local machine; if offline, disabled (`--local` /
# `CAC_TEST_BOX=0`), or in CI, they fall back cleanly to local execution.
#
#   scripts/test-changed.sh               # uncommitted changes
#   scripts/test-changed.sh --since main  # committed changes since main + uncommitted
#   scripts/test-changed.sh --plan        # print planned commands without running
#   scripts/test-changed.sh --all         # run full suites
#   scripts/test-changed.sh --box         # force backend/app to run in the build box
#   scripts/test-changed.sh --local       # force backend/app to run locally

set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(git rev-parse --show-toplevel)"
since=""
mode=run
box_mode="${CAC_TEST_BOX:-auto}"

while [ $# -gt 0 ]; do
  case "$1" in
    --since) since="$2"; shift 2 ;;
    --plan) mode=plan; shift ;;
    --all) mode=all; shift ;;
    --box) box_mode=1; shift ;;
    --local) box_mode=0; shift ;;
    -h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "test-changed.sh: unknown option «$1»" >&2; exit 2 ;;
  esac
done

case "$box_mode" in
  1|true|yes) box_mode=1 ;;
  0|false|no) box_mode=0 ;;
  auto) ;;
  *) echo "test-changed.sh: invalid CAC_TEST_BOX=«$box_mode» (expected auto, 1, or 0)" >&2; exit 2 ;;
esac

# Fail fast on an invalid --since ref rather than letting git diff fail silently into "nothing to test".
if [ -n "$since" ] && ! git -C "$root" rev-parse --verify --quiet "$since^{commit}" >/dev/null; then
  echo "test-changed.sh: unknown reference «$since»" >&2
  exit 2
fi

changed=""
if [ "$mode" != all ]; then
  changed="$(
    cd "$root"
    { git diff --name-only ${since:+"$since"} HEAD 2>/dev/null; git diff --name-only; git diff --name-only --cached; git ls-files --others --exclude-standard; } | sort -u
  )"
fi

needs_full_gate=false
if [ "$mode" = all ]; then
  needs_full_gate=true
elif printf '%s\n' "$changed" | grep -qE '^backend/' || printf '%s\n' "$changed" | grep '^app/' | grep -qvE '^app/src-tauri/'; then
  needs_full_gate=true
fi

box_full=0
if $needs_full_gate; then
  if [ "$box_mode" = "1" ]; then
    if "$here/remote.sh" --full-gate-available >/dev/null 2>&1; then
      box_full=1
    else
      echo "test-changed.sh: full-gate build box is not provisioned on gstd; apply the updated build-box playbook/image or pass --local" >&2
      exit 1
    fi
  elif [ "$box_mode" = "0" ]; then
    box_full=0
  elif [ "${CI:-}" = "true" ] || [ "${CAC_BOX:-0}" = "1" ]; then
    box_full=0
  elif "$here/remote.sh" --full-gate-available >/dev/null 2>&1; then
    box_full=1
  else
    box_full=0
    echo "test-changed.sh: full-gate build box unavailable, running backend/app locally" >&2
  fi
fi

if [ "$mode" = all ]; then
  # Check cargo exit code via PIPESTATUS because grep exits 1 when no output lines match (command-and-control-529).
  plan='fail=0; rc=0; for c in voice core mcp ops diagram desktop; do [ -d "$c" ] || continue; echo "== $c"; (cd "$c" && cargo test --quiet 2>&1 | grep -E "^test .* FAILED|panicked|test result|^error"; s=("${PIPESTATUS[@]}"); test ${s[0]} -eq 0) || { s=$?; echo "test-changed.sh: FAILED $c" >&2; fail=$((fail + 1)); rc=$s; }; done'
  local_steps=""
  if [ "$box_full" -eq 1 ]; then
    plan="$plan"'; if [ -d backend ]; then echo "== backend"; (cd backend && go build ./... && go vet ./... && if [ -f ../infra/build-box/with-ephemeral-postgres.sh ]; then bash ../infra/build-box/with-ephemeral-postgres.sh go test -race -timeout 30m ./...; else with-ephemeral-postgres go test -race -timeout 30m ./...; fi) || { s=$?; echo "test-changed.sh: FAILED backend" >&2; fail=$((fail + 1)); rc=$s; }; fi'
    plan="$plan"'; if [ -d app ]; then echo "== app"; (cd app && bun install --frozen-lockfile && npx tsc --noEmit && TZ=America/Mexico_City bun run test) || { s=$?; echo "test-changed.sh: FAILED app" >&2; fail=$((fail + 1)); rc=$s; }; fi'
  else
    [ -d "$root/app" ] && local_steps="cd app && npx tsc --noEmit && bun run test"
    [ -d "$root/backend" ] && local_steps="${local_steps:+$local_steps$'\n'}cd backend && go build ./... && go vet ./... && go test -timeout 30m ./..."
  fi
  plan="$plan"'; if [ "$fail" -eq 1 ]; then exit "$rc"; elif [ "$fail" -gt 1 ]; then exit 1; fi'
else
  box_flag=""
  [ "$box_full" -eq 1 ] && box_flag="--box-full"
  plan="$(cd "$root" && SINCE="$since" python3 -I "$here/test_changed_plan.py" ${box_flag:+"$box_flag"} <<<"$changed")"
  local_steps="$(cd "$root" && python3 -I "$here/test_changed_plan.py" --local ${box_flag:+"$box_flag"} <<<"$changed")"
fi

[ -n "${local_steps:-}" ] && echo "$local_steps" | sed 's/^/  local: /' >&2
[ -n "$plan" ] && echo "$plan" | sed 's/^/  box: /' >&2
if [ -z "$plan" ] && [ -z "${local_steps:-}" ]; then
  echo "test-changed.sh: nothing to test"
  exit 0
fi
[ "$mode" = plan ] && exit 0

cd "$root"
box_err=""
box_fifo=""
trap 'rm -f "${box_err:-}" "${box_fifo:-}"' EXIT

failed=()
last_rc=0
while IFS= read -r step; do
  [ -z "$step" ] && continue
  echo "== $step"
  rc=0
  (cd "$root" && bash -c "$step") || rc=$?
  if [ "$rc" -ne 0 ]; then
    failed+=("$step")
    last_rc="$rc"
  fi
done <<<"${local_steps:-}"

if [ -n "$plan" ]; then
  box_err="$(mktemp)"
  box_fifo="$(mktemp -u)"
  mkfifo "$box_fifo"
  tee "$box_err" <"$box_fifo" >&2 &
  tee_pid=$!
  box_rc=0
  CAC_REQUIRE_FULL_GATE="$box_full" "$here/remote.sh" -- bash -c "$plan" 2>"$box_fifo" || box_rc=$?
  wait "$tee_pid" || true
  rm -f "$box_fifo"
  box_fifo=""
  if [ "$box_rc" -ne 0 ]; then
    last_rc="$box_rc"
    box_suites="$(sed -n 's/^test-changed\.sh: FAILED //p' "$box_err" || true)"
    if [ -n "$box_suites" ]; then
      while IFS= read -r suite; do
        [ -z "$suite" ] && continue
        failed+=("box: $suite")
      done <<<"$box_suites"
    else
      failed+=("box (remote.sh)")
    fi
  fi
  rm -f "$box_err"
  box_err=""
fi

if [ "${#failed[@]}" -gt 0 ]; then
  echo "test-changed.sh: FAILED:" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  if [ "${#failed[@]}" -eq 1 ]; then
    exit "$last_rc"
  fi
  exit 1
fi
