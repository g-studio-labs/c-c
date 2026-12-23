#!/usr/bin/env bash
# The only way an unattended session deploys an Edge Function to a production Supabase project with the full-access key.
# Before deploying it downloads the live version into backups/ (or records that the function did not exist), so every
# deploy can be undone with `restore`. It refuses a source that does not type-check, a function that needs a secret the
# project lacks, and a new function without an explicit verify_jwt. After deploying it checks the version went up, that
# the live source is byte-identical to what was deployed and that the function answers without a 5xx; if any check
# fails it restores the previous version by itself. Deploying the same source again changes nothing. The key is never
# printed. A restore first keeps the live version in backups/ too (it refuses if it cannot), so it can be undone. Every run goes to runs.jsonl.
#
#   prod-deploy-fn.sh <project-ref> <function> <source-dir> <cac-task-ref>             back up, deploy, verify
#   prod-deploy-fn.sh <project-ref> <function> <source-dir> <cac-task-ref> dry-run     back up and show the diff only
#   prod-deploy-fn.sh <project-ref> <function> <backup-dir> <cac-task-ref> restore     put back a backup of backups/ (or delete)
#
# <source-dir> holds supabase/functions/<function>/index.ts (a repo checkout or a package tree). Read the diff the
# dry-run writes before deploying: main can carry more than the piece you are shipping.
set -euo pipefail
# On the host, the install writes the one user allowed to run this (root-owned file beside the script): any other uid is
# refused before anything is read or sent. Not an environment variable: a caller could unset it.
required_user_file="$(dirname "$(readlink -f "$0")")/required-user"
if [ -e "$required_user_file" ] && [ "$(id -un)" != "$(cat "$required_user_file")" ]; then
  echo "REFUSED: this script runs only as $(cat "$required_user_file")" >&2; exit 2
fi
ref=${1:?project ref}; fn=${2:?function slug}; src=${3:?source or backup dir}; task=${4:?cac task ref}; mode=${5:-deploy}
case "$mode" in deploy|dry-run|restore) ;; *) echo "unknown mode: $mode" >&2; exit 2;; esac
here=${PROD_APPLY_HOME:?PROD_APPLY_HOME is not set}
log=${PROD_APPLY_LOG:-$here/runs.jsonl}
[ -e "$log" ] || install -m 640 /dev/null "$log"
cli=(npx -y supabase@3.5.0)
src=$(cd "$src" && pwd -P)
stamp=$(date -u +%FT%TZ)
# A restore puts back only a backup this script took: any other directory could delete or replace a live function.
if [ "$mode" = restore ]; then
  case "$src/" in "$(cd "$here" && pwd -P)/backups/$ref/$fn/"?*) ;; *) echo "REFUSED: restore takes only a backup under $here/backups/$ref/$fn" >&2; exit 2;; esac
  # Only what this user wrote and nobody else can change: a group-writable backup could be a session's.
  open=$(find "$here/backups" "$here/backups/$ref" "$here/backups/$ref/$fn" -maxdepth 0 \( ! -user "$(id -u)" -o -perm /022 \) -print; find "$src" \( ! -user "$(id -u)" -o -perm /022 \) -print)
  [ -z "$open" ] || { echo "REFUSED: others can write this backup: $(printf '%s' "$open" | head -n1)" >&2; exit 2; }
fi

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
# The CLI reads supabase/config.toml of the package and echoes what env(NAME) in it resolves to: it gets one variable and
# nothing else of what this runner holds (apply.service's EnvironmentFile has the 1Password token).
supa() { env -i PATH="$PATH" HOME="$HOME" SUPABASE_ACCESS_TOKEN="$token" "${cli[@]}" "$@"; }

api() { curl -sS -H "Authorization: Bearer $token" "https://api.supabase.com/v1/projects/$ref/$1"; }
live_meta() { api "functions/$fn" | python3 -I -c 'import json,sys; d=json.load(sys.stdin); print(json.dumps(d if d.get("slug") else {}))'; }
field() { python3 -I -c 'import json,sys; print(json.loads(sys.argv[1]).get(sys.argv[2], ""))' "$1" "$2"; }
download() {  # $1 = empty dir; leaves supabase/functions/<fn> (and the _shared files it uses) there
  (cd "$1" && supa functions download "$fn" --project-ref "$ref" --use-api >/dev/null 2>&1) || return 1
  rm -rf "$1/supabase/.temp"; [ -s "$1/supabase/functions/$fn/index.ts" ]
}
deploy_from() {  # $1 = dir, $2 = verify_jwt (true|false)
  local flag=(); [ "$2" = false ] && flag=(--no-verify-jwt)
  # npm reads .npmrc and the CLI reads config of the directory it runs in: run from an empty one of ours, aim it at the package.
  local tool; tool=$(mktemp -d)
  (cd "$tool" && supa functions deploy "$fn" --project-ref "$ref" --use-api --yes --workdir "$1" "${flag[@]}" 2>&1)
  rm -rf "$tool"
}
answers() {  # no 5xx and no connection error on an anonymous call; a cold start gets three tries
  local code i
  for i in 1 2 3; do
    code=$(curl -s -o /dev/null -w '%{http_code}' -X POST "https://$ref.supabase.co/functions/v1/$fn" \
      -H 'content-type: application/json' -d '{}' --max-time 60 || true)
    [ "$code" != 000 ] && [ "$code" -lt 500 ] && { echo "$code"; return 0; }
    sleep 5
  done
  echo "$code"; return 1
}
# Files the deploy uploads: the function dir plus every file it reaches through relative imports.
files_of() {
  python3 -I - "$1" "$fn" <<'EOF'
import os, re, sys
root, fn = sys.argv[1], sys.argv[2]
base = os.path.join(root, "supabase", "functions")
seen, todo = set(), [os.path.join(base, fn, f) for f in os.listdir(os.path.join(base, fn))]
imp = re.compile(r"""(?:from|import)\s*\(?\s*["'](\.{1,2}/[^"']+)["']""")
while todo:
    p = os.path.normpath(todo.pop())
    if p in seen or not p.startswith(root.rstrip("/") + "/") or os.path.islink(p) or not os.path.isfile(p): continue
    seen.add(p)
    if p.endswith((".ts", ".js", ".tsx", ".mjs")):
        for m in imp.findall(open(p, encoding="utf-8").read()):
            todo.append(os.path.join(os.path.dirname(p), m))
for p in sorted(seen): print(os.path.relpath(p, root))
EOF
}
same_tree() {  # $1 = dir A, $2 = dir B: every file the deploy of A uploads is byte-identical in B
  local f; while read -r f; do cmp -s "$1/$f" "$2/$f" || return 1; done < <(files_of "$1")
}
record() {  # status, before, after, backup, smoke, note
  python3 -I -c 'import json,sys; print(json.dumps(dict(zip(["at","ref","dir","task","mode","status","function","version_before","version_after","backup","smoke","note"], sys.argv[1:]))))' \
    "$stamp" "$ref" "$src" "$task" "$mode-fn" "$1" "$fn" "$2" "$3" "$4" "$5" "$6" >> "$log"
  echo "status: $1 · $fn v$2 → v$3 · backup: $4 · smoke: $5${6:+ · $6}"
}

take_backup() {  # $1 = verify_jwt to record when the function does not exist; sets $bdir, $absent
  bdir=$here/backups/$ref/$fn/$(date -u +%Y%m%dT%H%M%SZ)-v${v_before:-none}
  # Explicit modes: under the shared tree's default ACL the umask does not apply.
  for d in "$here/backups" "$here/backups/$ref" "$here/backups/$ref/$fn"; do [ -d "$d" ] || mkdir -m 750 "$d"; done
  # Never into a directory that exists: it could be the very backup being restored.
  mkdir -m 750 "$bdir" || { echo "backup directory $bdir already exists; nothing changed" >&2; return 1; }
  if [ "$before" = "{}" ]; then absent=True; else absent=False; download "$bdir" || { echo "could not download the live version; nothing changed" >&2; return 1; }; fi
  python3 -I -c 'import json,sys; m=json.loads(sys.argv[1]); json.dump({"absent": sys.argv[2]=="True", "verify_jwt": m.get("verify_jwt", sys.argv[3]=="true"), "version": m.get("version"), "taken_at": sys.argv[4]}, open(sys.argv[5],"w"), indent=1)' \
    "$before" "$absent" "$1" "$stamp" "$bdir/meta.json"
}

before=$(live_meta); v_before=$(field "$before" version)

if [ "$mode" = restore ]; then
  [ -s "$src/meta.json" ] || { echo "REFUSED: $src is not a backup (no meta.json)" >&2; exit 2; }
  # Whatever is live now is about to be replaced or deleted: keep it first, so the restore can itself be undone. If it
  # cannot be kept, nothing is touched.
  take_backup "$(field "$before" verify_jwt | tr 'A-Z' 'a-z')" || exit 1
  chmod -R g-w,o-w "$bdir"
  echo "pre-restore backup: $bdir"
  if [ "$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["absent"])' "$src/meta.json")" = True ]; then
    (cd "$src" && supa functions delete "$fn" --project-ref "$ref" --yes 2>&1) || true
    after=$(live_meta)
    if [ "$after" = "{}" ]; then record ok "$v_before" none "$src" - "function did not exist before; deleted"; exit 0; fi
    record restore-failed "$v_before" "$(field "$after" version)" "$src" - "delete did not take"; exit 1
  fi
  jwt=$(python3 -I -c 'import json,sys; print(str(json.load(open(sys.argv[1]))["verify_jwt"]).lower())' "$src/meta.json")
  deploy_from "$src" "$jwt"
  after=$(live_meta); smoke=$(answers) || { record restore-failed "$v_before" "$(field "$after" version)" "$src" "$smoke" "no answer"; exit 1; }
  record ok "$v_before" "$(field "$after" version)" "$src" "$smoke" "backup redeployed"; exit 0
fi

[ -s "$src/supabase/functions/$fn/index.ts" ] || { echo "REFUSED: $src/supabase/functions/$fn/index.ts missing" >&2; exit 2; }
git_note=
# No git on the package: its repository settings (filters, attributes, a worktree) are commands, and this user holds the key.
deno check "$src/supabase/functions/$fn/index.ts" >/dev/null 2>&1 || { echo "REFUSED: deno check fails on $fn/index.ts" >&2; exit 2; }

needed=$(cd "$src" && files_of "$src" | xargs grep -ohE 'Deno\.env\.get\("[A-Z0-9_]+"\)!' | grep -oE '"[A-Z0-9_]+"' | tr -d '"' | sort -u || true)
have=$(api secrets | python3 -I -c 'import json,sys; print("\n".join(s["name"] for s in json.load(sys.stdin)))')
missing=$(comm -23 <(printf '%s\n' $needed | sed '/^$/d') <(printf '%s\n' $have | sort -u) | paste -sd' ')
[ -z "$missing" ] || { echo "REFUSED: the project lacks secrets the function requires: $missing" >&2; exit 2; }

if [ "$before" = "{}" ]; then
  jwt=$(python3 -I - "$src/supabase/config.toml" "$fn" <<'EOF'
import re, sys
try: t = open(sys.argv[1]).read()
except OSError: t = ""
m = re.search(r"\[functions\." + re.escape(sys.argv[2]) + r"\][^\[]*?verify_jwt\s*=\s*(true|false)", t)
print(m.group(1) if m else "")
EOF
)
  [ -n "$jwt" ] || { echo "REFUSED: new function; set [functions.$fn] verify_jwt in $src/supabase/config.toml" >&2; exit 2; }
else
  jwt=$(field "$before" verify_jwt | tr 'A-Z' 'a-z')
fi

take_backup "$jwt" || exit 1
(cd "$bdir" && find . -type f ! -name SHA256SUMS -exec sha256sum {} + > SHA256SUMS)
: > "$bdir/changes.diff"
chmod -R g-w,o-w "$bdir"
while read -r f; do diff -u --label "live/$f" --label "new/$f" "$bdir/$f" "$src/$f" 2>/dev/null >> "$bdir/changes.diff" || true; done < <(files_of "$src")
echo "backup: $bdir · verify_jwt=$jwt · $(grep -c '^[-+][^-+]' "$bdir/changes.diff" || true) changed lines (changes.diff)"

if [ "$absent" = False ] && same_tree "$src" "$bdir"; then rm -rf "$bdir"; record already-live "$v_before" "$v_before" "$bdir" - "$git_note"; exit 0; fi
if [ "$mode" = dry-run ]; then record dry-run "$v_before" - "$bdir" - "$git_note"; exit 0; fi

deploy_from "$src" "$jwt"
after=$(live_meta); v_after=$(field "$after" version)
check=$(mktemp -d); trap 'rm -rf "$check"' EXIT
problem=
[ -n "$v_after" ] && [ "${v_after:-0}" -gt "${v_before:-0}" ] || problem="version did not go up"
[ -z "$problem" ] && [ "$(field "$after" status)" != ACTIVE ] && problem="not ACTIVE"
[ -z "$problem" ] && [ "$(field "$after" verify_jwt | tr 'A-Z' 'a-z')" != "$jwt" ] && problem="verify_jwt changed"
[ -z "$problem" ] && { download "$check" && same_tree "$src" "$check" || problem="live source differs from what was deployed"; }
smoke=-; [ -z "$problem" ] && { smoke=$(answers) || problem="no answer without a 5xx"; }
if [ -z "$problem" ]; then record ok "$v_before" "$v_after" "$bdir" "$smoke" "$git_note"; exit 0; fi

echo "verify failed ($problem); restoring the previous version" >&2
"$0" "$ref" "$fn" "$bdir" "$task" restore || true
record verify-failed-restored "$v_before" "$v_after" "$bdir" "$smoke" "$problem"; exit 1
