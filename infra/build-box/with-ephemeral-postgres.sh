#!/usr/bin/env bash
# Runs a command against an isolated, disposable in-memory PostgreSQL 18 cluster
# inside the build box so concurrent worktree runs never collide or write to node disk.

set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "with-ephemeral-postgres: missing command" >&2
  exit 2
fi

# Ensure PostgreSQL server binaries (initdb, pg_ctl, createdb) are on PATH.
if ! command -v initdb >/dev/null 2>&1; then
  pg_bin="$(ls -d /usr/lib/postgresql/*/bin 2>/dev/null | sort -V | tail -n1 || true)"
  if [[ -n "$pg_bin" ]]; then
    export PATH="$pg_bin:$PATH"
  fi
fi

for tool in initdb pg_ctl createdb python3; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "with-ephemeral-postgres: required tool not found: $tool" >&2
    exit 127
  fi
done

# Prefer /dev/shm (RAM-backed tmpfs) when writable with enough room; fall back to TMPDIR.
pick_ram_dir() {
  if [[ -n "${PG_RAM_DIR:-}" ]]; then
    mkdir -p "$PG_RAM_DIR"
    printf '%s\n' "$PG_RAM_DIR"
    return
  fi
  if [[ -d /dev/shm && -w /dev/shm ]]; then
    local avail_kib
    avail_kib="$(df -Pk /dev/shm | awk 'NR==2 {print $4}')"
    if [[ "${avail_kib:-0}" -ge 262144 ]]; then
      printf '%s\n' "/dev/shm"
      return
    fi
  fi
  printf '%s\n' "${TMPDIR:-/tmp}"
}

# Reap leftover ephemeral Postgres directories whose postmaster PID is no longer alive (e.g. after SIGKILL).
reap_stale_clusters() {
  local base="$1"
  local dir pidfile pid
  for dir in "${base%/}"/cac-pg*; do
    [[ -d "$dir" ]] || continue
    pidfile="$dir/data/postmaster.pid"
    if [[ -f "$pidfile" ]]; then
      pid="$(head -n1 "$pidfile" 2>/dev/null || true)"
      if [[ "$pid" =~ ^[0-9]+$ ]] && kill -0 "$pid" 2>/dev/null; then
        continue
      fi
      rm -rf "$dir"
    elif find "$dir" -maxdepth 0 -mmin +1 -print -quit 2>/dev/null | grep -q .; then
      # Directory has no postmaster.pid and is >1 minute old; safe to clean without racing concurrent initdb.
      rm -rf "$dir"
    fi
  done
}

ram_dir="$(pick_ram_dir)"
reap_stale_clusters "$ram_dir"
worktree="${CAC_WORKTREE:-local}"
worktree="${worktree//[^a-zA-Z0-9._-]/_}"
pg_root="$(mktemp -d "${ram_dir%/}/cac-pg-${worktree}.XXXXXX")"
pg_data="$pg_root/data"
pg_sock="$pg_root/sock"
pg_log="$pg_root/postgres.log"
mkdir -p "$pg_data" "$pg_sock"
chmod 0700 "$pg_data" "$pg_sock"

cleanup() {
  local rc=$?
  if [[ -f "$pg_data/postmaster.pid" ]]; then
    pg_ctl -D "$pg_data" -m immediate stop >/dev/null 2>&1 || true
  fi
  rm -rf "$pg_root"
  exit "$rc"
}
trap cleanup EXIT INT TERM

# Match CI collation/encoding (backend.yml) and skip fsync during initdb on tmpfs.
initdb -D "$pg_data" -U postgres -A trust --locale=C --encoding=UTF8 --no-sync >/dev/null

pick_port() {
  python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
}

pg_port=""
started=false
for _ in 1 2 3 4 5; do
  pg_port="$(pick_port)"
  pg_opts="-F -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c shared_buffers=128MB -c max_connections=200 -c unix_socket_directories=$pg_sock -c listen_addresses=127.0.0.1 -p $pg_port"
  if pg_ctl -D "$pg_data" -l "$pg_log" -o "$pg_opts" -w -t 30 start >/dev/null 2>&1; then
    started=true
    break
  fi
done

if ! $started; then
  echo "with-ephemeral-postgres: failed to start PostgreSQL" >&2
  cat "$pg_log" >&2 || true
  exit 1
fi

createdb -h "$pg_sock" -p "$pg_port" -U postgres cac >/dev/null

export DB_HOST="127.0.0.1"
export DB_PORT="$pg_port"
export DB_USER="postgres"
export DB_PASSWORD="postgres"
export DB_NAME="cac"
export DB_SSLMODE="disable"

"$@"
