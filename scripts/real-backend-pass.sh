#!/usr/bin/env bash
# The native app against a REAL backend: this tree's Go server over a throwaway
# Postgres on this machine, a request asked with a personal token, and the app
# listing it, showing it, declining it and reading it back
# (command-and-control-779). Also a PNG of the real `cac-desktop` before and after.
#
#   scripts/real-backend-pass.sh --out captures
#   scripts/real-backend-pass.sh --bin-dir bins --keep-bins   # keep what the box built
#   scripts/real-backend-pass.sh --bin-dir bins               # reuse it
#
# The app is built in the build box (never here, see CLAUDE.md) and only run
# here. Needs: go, initdb/pg_ctl/createdb, curl, python3; for the pictures also
# Xvfb, xdotool and maim. Nothing of the real environment reaches the server,
# and everything started here is stopped on the way out.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/.." && pwd)"
test_name=against_a_real_server

# Runs inside the box: the desktop test binary and the app, stripped.
if [[ "${1:-}" == --build ]]; then
  [[ "${CAC_BOX:-}" == 1 ]] || { echo "real-backend-pass: --build runs in the build box" >&2; exit 2; }
  cd "$root/desktop"
  cargo test --locked --bin cac-desktop --no-run --message-format=json >"$CAC_OUT/build.json"
  exe="$(python3 -I -c '
import json, sys
for line in open(sys.argv[1]):
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["executable"])
' "$CAC_OUT/build.json")"
  rm "$CAC_OUT/build.json"
  cargo build --locked --bin cac-desktop >&2
  cp "$exe" "$CAC_OUT/desktop-tests"
  cp "${CARGO_TARGET_DIR:-$root/target}/debug/cac-desktop" "$CAC_OUT/cac-desktop"
  # All symbols: with them the two weigh over 1 GB, too much to bring back.
  strip "$CAC_OUT/desktop-tests" "$CAC_OUT/cac-desktop"
  exit 0
fi

out="" bins="" keep=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --out) out="$(realpath -m "$2")"; shift 2 ;;
    --bin-dir) bins="$(realpath -m "$2")"; shift 2 ;;
    --keep-bins) keep=true; shift ;;
    *) echo "real-backend-pass: unknown «$1»" >&2; exit 2 ;;
  esac
done
for tool in go initdb pg_ctl createdb curl python3; do
  command -v "$tool" >/dev/null || { echo "real-backend-pass: needs $tool" >&2; exit 2; }
done
if [[ -n "$out" ]]; then
  for tool in Xvfb xdotool maim; do
    command -v "$tool" >/dev/null || { echo "real-backend-pass: --out needs $tool" >&2; exit 2; }
  done
  mkdir -p "$out"
fi

work="$(mktemp -d)"
pids=()
stop_all() {
  local pid
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  [[ -f "$work/pg/postmaster.pid" ]] && pg_ctl -D "$work/pg" -m immediate stop >/dev/null 2>&1
  rm -rf "$work"
}
trap stop_all EXIT
trap 'exit 130' INT TERM

if [[ -z "$bins" ]]; then bins="$work/bins"; keep=false; fi
if [[ ! -x "$bins/desktop-tests" || ! -x "$bins/cac-desktop" ]]; then
  echo "real-backend-pass: building the app in the box" >&2
  (cd "$root" && scripts/remote.sh --out "$bins" -- scripts/real-backend-pass.sh --build)
elif ! $keep; then
  echo "real-backend-pass: reusing the binaries in $bins" >&2
fi

free_port() { python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }

echo "real-backend-pass: throwaway Postgres" >&2
initdb -D "$work/pg" -A trust -U postgres >"$work/initdb.log"
pg_ctl -D "$work/pg" -w -l "$work/pg.log" -o "-k $work -h ''" start >/dev/null
createdb -h "$work" -U postgres cac

echo "real-backend-pass: building and starting the backend" >&2
(cd "$root/backend" && go build -o "$work/server" ./cmd)
port="$(free_port)"
url="http://127.0.0.1:$port"
password="real-pass-$RANDOM$RANDOM"
# From an empty directory and an empty environment: no `.env`, no real secret.
(cd "$work" && exec env -i PATH="$PATH" HOME="$work" PORT="$port" APP_ENV=development \
  DATABASE_URL="host=$work user=postgres dbname=cac sslmode=disable" \
  ADMIN_USERNAME=ana ADMIN_PASSWORD="$password" \
  JWT_SECRET_ACCESS="throwaway-a-$RANDOM$RANDOM" JWT_SECRET_REFRESH="throwaway-r-$RANDOM$RANDOM" \
  INGEST_KEY_SECRET="throwaway-i-$RANDOM$RANDOM" ./server) >"$work/server.log" 2>&1 &
pids+=("$!")
for _ in $(seq 300); do
  curl -s -o /dev/null "$url/api/v1/auth/me" && break
  kill -0 "${pids[-1]}" 2>/dev/null || { tail -30 "$work/server.log" >&2; exit 1; }
  sleep 0.2
done

# A space, a list, a task, a personal token, and with that token: a command to
# run, a question, and a thing to obtain already answered from a session.
cat >"$work/seed.py" <<'PY'
import json, sys, urllib.request
url, password, out = sys.argv[1:]
def call(method, path, token="", body=None):
    req = urllib.request.Request(url + path, method=method, data=None if body is None else json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    if token:
        req.add_header("Authorization", "Bearer " + token)
    try:
        with urllib.request.urlopen(req, timeout=20) as res:
            reply = json.load(res)
    except urllib.error.HTTPError as error:
        sys.exit(f"{method} {path}: {error.code} {error.read().decode()[:400]}")
    return reply["data"]
login = call("POST", "/api/v1/auth/login", body={"username": "ana", "password": password, "client": "desktop"})
me = login["accessToken"]
org = call("GET", "/api/v1/organizations/", me)[0]["id"]
space = call("POST", "/api/v1/task-spaces/", me, {"orgId": org, "name": "Demo"})["id"]
lst = call("POST", f"/api/v1/task-spaces/{space}/lists", me, {"name": "Pending"})["id"]
task = call("POST", f"/api/v1/task-lists/{lst}/tasks", me, {"title": "Rehearse the restore"})["id"]
pat = call("POST", "/api/v1/auth/tokens", me, {"name": "agent", "scopes": ["tasks:write"]})["value"]
def ask(kind, summary, body):
    return call("POST", "/api/v1/requests", pat, {"taskId": task, "kind": kind, "summary": summary, "body": body, "session": "a5ca5ca5-real-pass"})["code"]
run = ask("run", "Run the restore drill on the copy", {"command": "make restore-drill", "where": "Your terminal", "expected": "OK"})
ask("decide", "Which copy do we rehearse on?", {"question": "Which copy do we rehearse on?", "options": [{"label": "The newest", "consequence": "closest to today", "recommended": True}, {"label": "Last month's", "consequence": "already checked"}]})
chat = ask("obtain", "The export of last year", {"what": "The export of last year", "from": "Whoever runs the old system"})
call("POST", f"/api/v1/requests/{chat}/answer", pat, {"note": "It is in the shared folder", "session": "e2e5e551-real-pass"})
with open(out, "w") as f:
    json.dump({"run": run, "chat": chat, "pat": pat, "session": {"session": login["session"], "accessToken": login["accessToken"], "refreshToken": login["refreshToken"]}}, f)
PY
python3 -I "$work/seed.py" "$url" "$password" "$work/seed.json"
read_seed() { python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$work/seed.json" "$1"; }
code="$(read_seed run)"
chat="$(read_seed chat)"

# The real app, on a virtual screen, showing what the real server serves.
shoot() {
  local name="$1" link="$2" click="${3:-}" data="$work/data-$1" wid="" n display app x
  mkdir -p "$data/cac-desktop" "$work/run-$name"
  chmod 700 "$work/run-$name"
  python3 -I -c 'import json,sys; json.dump(json.load(open(sys.argv[1]))["session"], sys.stdout)' "$work/seed.json" >"$data/cac-desktop/session.json"
  . "$here/xdisplay.sh"
  display="$(free_display)"
  Xvfb "$display" -screen 0 1400x1100x24 -nolisten tcp >"$work/xvfb.log" 2>&1 &
  x=$!
  pids+=("$x")
  for _ in $(seq 50); do DISPLAY="$display" xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.2; done
  env -u WAYLAND_DISPLAY DISPLAY="$display" VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
    XDG_DATA_HOME="$data" XDG_RUNTIME_DIR="$work/run-$name" XDG_CACHE_HOME="$work/cache-$name" XDG_STATE_HOME="$work/state-$name" \
    CAC_API_URL="$url" CAC_DESKTOP_NO_UPDATE_CHECK=1 LANG=es_MX.UTF-8 DBUS_SESSION_BUS_ADDRESS=disabled: \
    "$bins/cac-desktop" "$link" >"$work/app-$name.log" 2>&1 &
  app=$!
  pids+=("$app")
  for n in $(seq 10); do
    sleep 5
    kill -0 "$app" 2>/dev/null || { tail -20 "$work/app-$name.log" >&2; return 1; }
    wid="$(DISPLAY="$display" xdotool search --pid "$app" 2>/dev/null | tail -1)" || true
    if [[ -n "$click" && -n "$wid" ]]; then
      DISPLAY="$display" xdotool mousemove --window "$wid" "${click%,*}" "${click#*,}" click 1
      sleep 3
    fi
    DISPLAY="$display" maim -u ${wid:+-i "$wid"} "$out/$name.png" && python3 -I "$here/visual_pass_check.py" "$out/$name.png" && break
  done
  kill "$app" "$x" 2>/dev/null || true
  wait "$app" "$x" 2>/dev/null || true
  echo "real-backend-pass: $out/$name.png"
}
[[ -n "$out" ]] && shoot real-open "cac://requests?open=$code"

echo "real-backend-pass: the app against $url" >&2
env CAC_REAL_URL="$url" CAC_REAL_PASSWORD="$password" CAC_REAL_RUN="$code" CAC_REAL_CHAT="$chat" \
  "$bins/desktop-tests" --ignored --exact "requests::tests::${test_name}_a_run_is_listed_seen_and_declined" --nocapture | tee "$work/test.log"
# A filter that matches nothing also «passes».
grep -q '^test result: ok\. 1 passed' "$work/test.log" || { echo "real-backend-pass: the test did not run" >&2; exit 1; }

echo "real-backend-pass: read back with the token" >&2
curl -sf -H "Authorization: Bearer $(read_seed pat)" "$url/api/v1/requests/$code" | python3 -I -c '
import json, sys
r = json.load(sys.stdin)["data"]
print(r["code"], r["status"], json.dumps(r["answer"], sort_keys=True), "via", r["answeredVia"])
assert r["status"] == "answered" and r["answer"]["declined"] is True and r["answer"]["reason"] == "not this week"
'

# «Resueltos», unfolded by its filter.
[[ -n "$out" ]] && shoot real-resolved "cac://requests" "518,224"
echo "real-backend-pass: OK"
