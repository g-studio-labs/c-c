#!/usr/bin/env bash
# The only way an unattended session writes to a production Supabase database with the full-access key.
# apply_queue.py has already refused what cannot be undone (parse-tree check and ensayo, see its docstring); here the
# file only has to exist. apply.sql carries no transaction control: every call wraps the whole file in one
# transaction (BEGIN ... COMMIT in a single request, since the Management API takes no psql flags), so the backup
# always shares the change's transaction. It runs apply twice: the second run must succeed and verify must report the
# same state after both runs. Then it logs every run with file hashes and how the package was rehearsed
# (PROD_APPLY_ENSAYO: dynamic or static-only). The key is read from 1Password and never printed.
#
#   prod-apply.sh <project-ref> <package-dir> <cac-task-ref>        apply + re-apply + verify
#   prod-apply.sh <project-ref> <package-dir> <cac-task-ref> restore         restore.sql the same way as apply.sql
#   prod-apply.sh <project-ref> <package-dir> <cac-task-ref> restore-auto
# apply_queue.py writes auto-backup.sql, auto-size.sql and restore-auto.sql into the staged package (autobackup.py):
# the first apply runs auto-backup.sql and apply.sql in one transaction, the re-apply auto-backup2.sql (its own copies,
# under the _r2 names) and apply.sql in another, after auto-size.sql shows the copies fit
# PROD_APPLY_BACKUP_MAX_BYTES (default 256 MB); restore-auto puts those rows back.
set -euo pipefail
# On the host, the install writes the one user allowed to run this (root-owned file beside the script): any other uid is
# refused before anything is read or sent. Not an environment variable: a caller could unset it.
required_user_file="$(dirname "$(readlink -f "$0")")/required-user"
if [ -e "$required_user_file" ] && [ "$(id -un)" != "$(cat "$required_user_file")" ]; then
  echo "REFUSED: this script runs only as $(cat "$required_user_file")" >&2; exit 2
fi
ref=${1:?project ref}; dir=${2:?package dir}; task=${3:?cac task ref}; mode=${4:-apply}
log=${PROD_APPLY_LOG:-${PROD_APPLY_HOME:?PROD_APPLY_HOME is not set}/runs.jsonl}
# An explicit mode: under the shared tree's default ACL the umask does not apply.
[ -e "$log" ] || install -m 640 /dev/null "$log"
# A restore is a change like any other: apply_queue.py checked restore.sql as it checks apply.sql, and it runs the same
# way (backup in its transaction, twice, verify unchanged).
case $mode in
  apply) change=apply.sql; needed="apply.sql restore.sql verify.sql auto-backup.sql auto-backup2.sql auto-size.sql" ;;
  restore) change=restore.sql; needed="restore.sql verify.sql auto-backup.sql auto-backup2.sql auto-size.sql" ;;
  restore-auto) needed="restore-auto.sql" ;;
  *) echo "REFUSED: unknown mode $mode" >&2; exit 2 ;;
esac
for f in $needed; do [ -s "$dir/$f" ] && [ ! -L "$dir/$f" ] || { echo "REFUSED: $dir/$f missing or a link" >&2; exit 2; }; done
max_bytes=${PROD_APPLY_BACKUP_MAX_BYTES:-268435456}

# The key lives in this shell's memory for one run: no file, and it is passed to curl or the CLI only.
: "${FULL_ACCESS_OP_REF:?FULL_ACCESS_OP_REF is not set (the apply credentials file)}"
token=$(op read "$FULL_ACCESS_OP_REF" 2>/dev/null)
[ -n "$token" ] || { echo "no key (1Password)" >&2; exit 2; }

# Whatever a tool prints, the exact secrets this run holds (the key, and any variable named like a token, key, secret or
# password) are replaced, in the forms an error message gives them back: raw, JSON-escaped, url-encoded, base64 at any
# alignment, hex. RUNNER_SECRET carries the key to the filter alone.
redact() {
  RUNNER_SECRET=$token python3 -I -c '
import base64, json, os, re, sys, urllib.parse
vals = {v for k, v in os.environ.items() if re.search(r"TOKEN|SECRET|PASSWORD|KEY|CREDENTIAL", k, re.I) and len(v) >= 6}
vals.discard("")
forms = set()
for v in vals:
    b = v.encode()
    forms |= {v, json.dumps(v)[1:-1], urllib.parse.quote(v, safe=""), urllib.parse.quote_plus(v), b.hex(), b.hex().upper()}
    for enc in (base64.b64encode, base64.urlsafe_b64encode):
        for pad, lead in ((0, 0), (1, 2), (2, 3)):
            e = enc(b"x" * pad + b).decode().rstrip("=")
            forms |= {e[lead:], e[lead:(pad + len(b)) // 3 * 4]}
forms = sorted((f for f in forms if len(f) >= 6), key=len, reverse=True)
for line in sys.stdin.buffer:
    text = line.decode("utf-8", "surrogateescape")
    for f in forms:
        text = text.replace(f, "<redacted>")
    sys.stdout.buffer.write(text.encode("utf-8", "surrogateescape")); sys.stdout.buffer.flush()
'
}
exec > >(redact) 2> >(redact >&2)

# sql files, joined and wrapped in one transaction; prints the API answer. It succeeds only on a 2xx whose body is the
# JSON list of rows the query endpoint returns: a dead network, a 401, an HTML error page or an empty body all fail.
run() {
  local out code
  out=$(python3 -I -c 'import json,sys; print(json.dumps({"query": "begin;\n" + "\n;\n".join(open(f).read() for f in sys.argv[1:]) + "\n;\ncommit;"}))' "$@" |
    curl -sS -w '\n%{http_code}' -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
      -X POST "https://api.supabase.com/v1/projects/$ref/database/query" --data-binary @-) || true
  code=${out##*$'\n'}; out=${out%$'\n'*}
  [ "$code" != "$out" ] || out=
  printf '%s\n' "$out"
  [[ $code =~ ^2[0-9][0-9]$ ]] || return 1
  printf '%s' "$out" | python3 -I -c 'import json,sys; sys.exit(0 if isinstance(json.load(sys.stdin), list) else 1)' 2>/dev/null
}

stamp=$(date -u +%FT%TZ)
hashes=$(cd "$dir" && sha256sum $(ls $needed apply.sql 2>/dev/null | sort -u) | awk '{print $1}' | paste -sd,)
status=ok; a1=; a2=; v=; r=
if [ "$mode" = restore-auto ]; then
  r=$(run "$dir/restore-auto.sql") || status=restore-failed
else
  size=$(run "$dir/auto-size.sql" | grep -o '"bytes": *"\?[0-9]*' | grep -o '[0-9]*$' | head -n1 || true)
  if ! [[ "${size:-}" =~ ^[0-9]+$ ]]; then status=backup-size-unknown
  elif [ "$size" -gt "$max_bytes" ]; then status=backup-too-large
  fi
  if [ $status = ok ]; then a1=$(run "$dir/auto-backup.sql" "$dir/$change") || status=apply-failed; fi
  if [ $status = ok ]; then v1=$(run "$dir/verify.sql") || status=verify-failed; fi
  if [ $status = ok ]; then a2=$(run "$dir/auto-backup2.sql" "$dir/$change") || status=reapply-failed; fi
  if [ $status = ok ]; then v=$(run "$dir/verify.sql") || status=verify-failed; fi
  [ $status != ok ] || [ "$v1" = "$v" ] || status=reapply-changed-state
fi
# What the log keeps is redacted like what is printed.
a1=$(printf '%s' "$a1" | redact); a2=$(printf '%s' "$a2" | redact); v=$(printf '%s' "$v" | redact); r=$(printf '%s' "$r" | redact)
python3 -I -c 'import json,sys; print(json.dumps(dict(zip(["at","ref","dir","task","mode","status","sha256","apply","reapply","verify","restore","ensayo","auto"], sys.argv[1:]))))' \
  "$stamp" "$ref" "$(cd "$dir" && pwd -P)" "$task" "$mode" "$status" "$hashes" "$a1" "$a2" "$v" "$r" "${PROD_APPLY_ENSAYO:-unknown}" "${PROD_APPLY_AUTO_STAMP:-}" >> "$log"
echo "status: $status"; echo "apply: $a1"; echo "reapply: $a2"; echo "verify: $v"; [ -z "$r" ] || echo "restore: $r"
[ $status = ok ]
