#!/usr/bin/env bash
# The only way an unattended session writes to a production Supabase database with the full-access key.
# apply_queue.py has already refused what cannot be undone (see its docstring); the checks here are a second lock.
# It runs apply twice: the second run must succeed and verify must report the same state after both runs. Then it
# logs every run with file hashes. The key is read from 1Password and never printed.
#
#   prod-apply.sh <project-ref> <package-dir> <cac-task-ref>        apply + re-apply + verify
#   prod-apply.sh <project-ref> <package-dir> <cac-task-ref> restore
set -euo pipefail
ref=${1:?project ref}; dir=${2:?package dir}; task=${3:?cac task ref}; mode=${4:-apply}
log=${PROD_APPLY_LOG:-${PROD_APPLY_HOME:?PROD_APPLY_HOME is not set}/runs.jsonl}
for f in apply.sql restore.sql verify.sql; do [ -s "$dir/$f" ] || { echo "REFUSED: $dir/$f missing" >&2; exit 2; }; done
grep -qi 'dwit_backup\.' "$dir/apply.sql" || { echo "REFUSED: apply.sql saves no backup into dwit_backup.*" >&2; exit 2; }
if grep -Eiq '\b(drop|truncate)\s+(table|schema)?\s*(if\s+exists\s+)?(public|app|auth|storage)\.' "$dir/apply.sql"; then
  echo "REFUSED: apply.sql drops or truncates a live table; that goes to José" >&2; exit 2
fi

cache="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/prod-apply-full.token"
if [ -s "$cache" ] && [ $(( $(date +%s) - $(stat -c %Y "$cache") )) -lt 43200 ]; then token=$(cat "$cache")
else
  : "${FULL_ACCESS_OP_REF:?FULL_ACCESS_OP_REF is not set (the apply credentials file)}"
  token=$(op read "$FULL_ACCESS_OP_REF" 2>/dev/null)
  [ -n "$token" ] || { echo "no key (1Password)" >&2; exit 2; }
  (umask 077; printf '%s' "$token" > "$cache")
fi

run() {  # $1 = sql file; prints the API answer, fails on an SQL error
  local out
  out=$(python3 -I -c 'import json,sys; print(json.dumps({"query": open(sys.argv[1]).read()}))' "$1" |
    curl -sS -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
      -X POST "https://api.supabase.com/v1/projects/$ref/database/query" --data-binary @-)
  printf '%s\n' "$out"
  if printf '%s' "$out" | grep -q '"message"' && printf '%s' "$out" | grep -qi 'error'; then return 1; fi
}

stamp=$(date -u +%FT%TZ); hashes=$(cd "$dir" && sha256sum apply.sql restore.sql verify.sql | awk '{print $1}' | paste -sd,)
status=ok; a1=; a2=; v=; r=
if [ "$mode" = restore ]; then
  r=$(run "$dir/restore.sql") || status=restore-failed
  v=$(run "$dir/verify.sql" || true)
else
  a1=$(run "$dir/apply.sql") || status=apply-failed
  v1=$(run "$dir/verify.sql" || true)
  if [ $status = ok ]; then a2=$(run "$dir/apply.sql") || status=reapply-failed; fi
  v=$(run "$dir/verify.sql") || [ $status != ok ] || status=verify-failed
  [ $status != ok ] || [ "$v1" = "$v" ] || status=reapply-changed-state
fi
python3 -I -c 'import json,sys; print(json.dumps(dict(zip(["at","ref","dir","task","mode","status","sha256","apply","reapply","verify","restore"], sys.argv[1:]))))' \
  "$stamp" "$ref" "$(cd "$dir" && pwd -P)" "$task" "$mode" "$status" "$hashes" "$a1" "$a2" "$v" "$r" >> "$log"
echo "status: $status"; echo "apply: $a1"; echo "reapply: $a2"; echo "verify: $v"; [ -z "$r" ] || echo "restore: $r"
[ $status = ok ]
