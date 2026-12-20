#!/usr/bin/env bash
# Corre un comando en la caja de compilación de gstd (`rust-box`) sobre una
# copia del árbol de trabajo, con lo no commiteado incluido, en vez de
# compilar en esta máquina. Ver command-and-control-464.
#
#   scripts/remote.sh -- cargo test                 # desde desktop/, core/…
#   scripts/remote.sh --out capturas -- ./pasada.sh # trae lo que deje en $CAC_OUT
#   scripts/remote.sh --sync-only
#   scripts/remote.sh --kill                        # corta lo que corra de este worktree
#   scripts/remote.sh --off                         # apaga la caja ya
#
# El comando corre en la misma subcarpeta desde la que se llama. La copia de
# allí es de usar y tirar: lo que el comando cambie en ella (las roturas de
# `/mutar`) no vuelve, y la siguiente sincronización lo pisa.
#
# `target/` es uno solo para todos los worktrees (CARGO_TARGET_DIR), y cargo
# nombra la unidad de un crate del workspace por su ruta RELATIVA: el `core/` de
# dos worktrees es la misma unidad. La frescura se decide por fechas, así que
# lo que un worktree compiló más tarde daba por bueno el código de otro (25-nov-2026,
# command-and-control-514: «0 passed; 236 filtered out» y un `org_admin` contra
# un core sin el método nuevo). `RUSTC_WORKSPACE_WRAPPER` (un enlace a `env`, que sólo ejecuta lo que recibe) entra en el hash sólo
# de los crates del workspace, no de las dependencias: cada worktree tiene el
# suyo y comparte lo caro.
#
# Una corrida nueva corta antes lo que quede de otra del mismo worktree: dos
# sobre la misma copia se pisan las roturas, y una que se dejó colgada seguía
# horas comiendo CPU (23-nov-2026: una prueba colgada, 4 h viva).
#
# Todo entra por el SSH de siempre (`ssh gstd`) y sólo toca el namespace
# `build`.

set -euo pipefail

HOST="${CAC_BUILD_HOST:-gstd}"
NS=build
BOX=rust-box
POD="$BOX-0"

# Una sola conexión para todas las llamadas: cada `ssh` nuevo es una
# aprobación del agente de llaves y un segundo de espera.
SSH=(ssh -o ControlMaster=auto -o "ControlPath=${XDG_RUNTIME_DIR:-/tmp}/cac-remote-%C" -o ControlPersist=120 -o BatchMode=yes)

# `ssh` junta sus argumentos en una línea para el shell de allá: sin citar
# cada uno, un argumento con espacios llega partido.
remote() {
  local line
  printf -v line '%q ' "$@"
  "${SSH[@]}" "$HOST" "$line"
}
kube() { remote kubectl -n "$NS" "$@"; }

# rsync llama a su «shell remoto» con el host por delante. El host aquí es el
# pod, así que se descarta y lo demás corre dentro de la caja.
if [[ "${1:-}" == --rsh ]]; then
  shift 2
  remote kubectl -n "$NS" exec -i "$POD" -- "$@"
  exit
fi

usage() { sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; exit "${1:-0}"; }

out="" sync_only=false off=false kill_only=false check_available=false check_full_gate=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --sync-only) sync_only=true; shift ;;
    --off) off=true; shift ;;
    --kill) kill_only=true; shift ;;
    --available) check_available=true; shift ;;
    --full-gate-available) check_full_gate=true; shift ;;
    -h | --help) usage ;;
    --) shift; break ;;
    *) echo "remote.sh: no entiendo «$1»" >&2; usage 2 >&2 ;;
  esac
done

if $check_available; then
  # Fast non-interactive probe so test-changed.sh can fall back cleanly when offline or in CI.
  command -v ssh >/dev/null 2>&1 || exit 1
  "${SSH[@]}" -o ConnectTimeout=3 "$HOST" "kubectl -n $NS get statefulset $BOX >/dev/null 2>&1"
  exit $?
fi
if $check_full_gate; then
  # Verify the StatefulSet template has dshm + bounded Go/Bun caches without waking a replicas=0 pod.
  command -v ssh >/dev/null 2>&1 || exit 1
  ss_json="$("${SSH[@]}" -o ConnectTimeout=3 "$HOST" "kubectl -n $NS get statefulset $BOX -o json 2>/dev/null")" || exit 1
  ready="$(
    python3 -I -c '
import json, sys
ss = json.loads(sys.stdin.read())
pod = ss.get("spec", {}).get("template", {}).get("spec", {})
vols = {v.get("name"): v for v in pod.get("volumes", []) if isinstance(v, dict)}
dshm = vols.get("dshm", {}).get("emptyDir", {})
if dshm.get("medium") != "Memory" or not dshm.get("sizeLimit"):
    sys.exit(1)
c = (pod.get("containers") or [{}])[0]
mounts = {m.get("name"): m.get("mountPath") for m in c.get("volumeMounts", []) if isinstance(m, dict)}
if mounts.get("dshm") != "/dev/shm":
    sys.exit(1)
env = {e.get("name"): e.get("value", "") for e in c.get("env", []) if isinstance(e, dict)}
for k in ("GOCACHE", "GOMODCACHE", "BUN_INSTALL_CACHE_DIR"):
    if not env.get(k, "").startswith("/work/"):
        sys.exit(1)
print(ss.get("status", {}).get("readyReplicas", 0))
' <<<"$ss_json"
  )" || exit 1
  if [[ "$ready" == "1" ]]; then
    kube exec "$POD" -- sh -c 'command -v go >/dev/null 2>&1 && command -v bun >/dev/null 2>&1 && command -v npx >/dev/null 2>&1 && command -v with-ephemeral-postgres >/dev/null 2>&1 && (command -v initdb >/dev/null 2>&1 || ls /usr/lib/postgresql/*/bin/initdb >/dev/null 2>&1) && (command -v pg_ctl >/dev/null 2>&1 || ls /usr/lib/postgresql/*/bin/pg_ctl >/dev/null 2>&1)' || exit 1
  fi
  exit 0
fi
if $off; then
  kube scale statefulset "$BOX" --replicas=0
  exit
fi
if ! $sync_only && ! $kill_only && [[ $# -eq 0 ]]; then
  echo "remote.sh: falta el comando, después de «--»" >&2
  exit 2
fi

scripts_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(git rev-parse --show-toplevel)"
here="$(git rev-parse --show-prefix)"
# Un worktree, una copia: dos worktrees de la misma rama no se pisan.
name="$(basename "$root")"
src="/work/src/$name"
remote_out="/work/out/$name"

touch_box() { kube annotate statefulset "$BOX" "cac.build/last-used=$(date +%s)" --overwrite >/dev/null; }

# Lo de este worktree es todo proceso que trabaja dentro de su copia: así se
# alcanza también lo que se salió de su grupo o quedó de una corrida cuyo
# `remote.sh` murió sin avisar (un SIGKILL aquí no deja hacer nada). Dice
# cuántos cortó.
# Kill any process belonging to this worktree (including daemonized postmaster clusters in /dev/shm or /work/tmp) and remove its cluster dirs.
sweep() {
  local wt="${name//[^a-zA-Z0-9._-]/_}"
  kube exec "$POD" -- sh -c '
    src="$1"; wt="$2"; n=0
    self_ppid=$(awk "/^PPid:/{print \$2}" /proc/$$/status 2>/dev/null)
    for d in /proc/[0-9]*; do
      pid=${d#/proc/}
      [ "$pid" = "$$" ] && continue
      [ -n "$self_ppid" ] && [ "$pid" = "$self_ppid" ] && continue
      cwd=$(readlink "$d/cwd" 2>/dev/null)
      case "$cwd" in
        "$src"|"$src"/*|"/dev/shm/cac-pg-$wt".*|"/work/tmp/cac-pg-$wt".*)
          kill -KILL "$pid" 2>/dev/null && n=$((n + 1))
          continue
          ;;
      esac
      cmd=$(tr "\0" " " <"$d/cmdline" 2>/dev/null || true)
      case "$cmd" in
        *"/dev/shm/cac-pg-$wt."* | *"/work/tmp/cac-pg-$wt."*)
          kill -KILL "$pid" 2>/dev/null && n=$((n + 1))
          ;;
      esac
    done
    rm -rf "/dev/shm/cac-pg-$wt".* "/work/tmp/cac-pg-$wt".* 2>/dev/null || true
    echo "$n"
  ' sh "$src" "$wt"
}
say_swept() {
  [[ "${1:-0}" -gt 0 ]] && echo "remote.sh: corté $1 procesos que seguían corriendo de $name" >&2
  return 0
}

if $kill_only; then
  [[ "$(kube get statefulset "$BOX" -o 'jsonpath={.status.readyReplicas}')" == 1 ]] || exit 0
  say_swept "$(sweep)"
  exit 0
fi

# Apuntar el uso ANTES de encender: el apagado corre cada 15 minutos y una
# caja recién encendida sin apuntar es, para él, una que no usa nadie.
touch_box
if [[ "$(kube get statefulset "$BOX" -o 'jsonpath={.status.readyReplicas}')" != 1 ]]; then
  echo "remote.sh: encendiendo la caja…" >&2
  kube scale statefulset "$BOX" --replicas=1 >/dev/null
  kube rollout status statefulset "$BOX" --timeout=300s >&2
fi

# Lo que git ignora (`target/`, `node_modules/`) no viaja, y `--delete` quita
# de allá lo que aquí ya no está: un `tests/viejo.rs` borrado aquí seguiría
# compilando allí.
ignored="$(mktemp)"
trap 'rm -f "$ignored"' EXIT
git -C "$root" ls-files --others --ignored --exclude-standard --directory | sed 's|^|/|' >"$ignored"
say_swept "$(sweep)"
kube exec "$POD" -- mkdir -p "$src" "$remote_out"
# La caché no se come el volumen: marca esta copia como usada, borra las de
# worktrees olvidados y, pasado el 70 %, lo que hace más tiempo que nadie usa
# de `target/`, y avisa si no basta. Va por la entrada estándar y desde la
# carpeta de este script: un worktree de una rama vieja no lo tiene. Que falle
# no frena la corrida. Ver command-and-control-580.
kube exec -i "$POD" -- python3 - --root /work --keep "$name" <"$scripts_dir/box_sweep.py" ||
  echo "remote.sh: no pude purgar la caché de la caja" >&2
# Por contenido y sin copiar fechas: con `-a` un fichero que se rompió allí y
# se devuelve desde aquí llegaba con su fecha de aquí, más vieja que la del
# último build, y cargo daba por bueno el binario con la rotura dentro (24-nov,
# un rojo falso en core y otro en el MCP). Así sólo lo que cambió de contenido
# se reescribe, con la hora de ahora, y cargo lo recompila.
# Never sync local node_modules or build artifacts; remote app/node_modules stays populated inside the box via bun install.
rsync -a --no-times --checksum --delete --exclude=/.git --exclude=node_modules --exclude=/app/dist --exclude=/app/dist-web --exclude=target/ --exclude-from="$ignored" -e "$0 --rsh" "$root/" "pod:$src/"

$sync_only && exit 0

if [[ "${CAC_REQUIRE_FULL_GATE:-0}" == "1" ]]; then
  kube exec "$POD" -- sh -c '
    for cmd in go bun npx with-ephemeral-postgres; do
      command -v "$cmd" >/dev/null 2>&1 || exit 1
    done
    (command -v initdb >/dev/null 2>&1 || ls /usr/lib/postgresql/*/bin/initdb >/dev/null 2>&1) || exit 1
    (command -v pg_ctl >/dev/null 2>&1 || ls /usr/lib/postgresql/*/bin/pg_ctl >/dev/null 2>&1) || exit 1
    case "${GOCACHE:-}" in /work/*) ;; *) exit 1 ;; esac
    case "${BUN_INSTALL_CACHE_DIR:-}" in /work/*) ;; *) exit 1 ;; esac
  ' || {
    echo "remote.sh: build box lacks full-gate tools/caches; re-provision build-box on gstd or pass --local" >&2
    exit 1
  }
fi

# Mientras el comando corre, se apunta el uso: una pasada de `/mutar` dura
# más de las dos horas del apagado. Si esta máquina se cae, deja de apuntarse
# y lo que quedara colgado se va con la caja.
# Y cada hora la misma purga de antes de copiar: con varias corridas a la vez
# `target/` crece también mientras alguien compila, y la purga del arranque no
# volvía a pasar. Entre dos corridas no crece nada, así que no hace falta un
# CronJob (ni aplicar el playbook). Si hay varias corridas, el candado de la
# purga deja pasar sólo a una. Ver command-and-control-580.
(
  n=0
  while sleep 300; do
    touch_box || true
    n=$((n + 1))
    if ((n % 12 == 0)); then
      kube exec -i "$POD" -- python3 - --root /work --keep "$name" <"$scripts_dir/box_sweep.py" >/dev/null 2>&1 || true
    fi
  done
) >/dev/null 2>&1 &
beat=$!

# El comando va con su propio grupo de procesos y su pid apuntado: `kubectl
# exec` sin terminal no pasa las señales, y un Ctrl-C aquí dejaría `cargo`
# compilando allí.
run="run-$$-$(date +%s)"
# Sin `--`: el `sh` de la caja es dash, y su `kill` lo toma por un pid
# («Illegal number»), falla callado y deja el comando vivo allá.
stop() {
  kube exec "$POD" -- sh -c "kill -TERM -\$(cat /work/tmp/$run.pid) 2>/dev/null; rm -f /work/tmp/$run.pid" || true
  sweep >/dev/null || true
}
finish() {
  # El `sleep` del latido primero: huérfano, seguiría vivo cinco minutos.
  pkill -P "$beat" 2>/dev/null || true
  kill "$beat" 2>/dev/null || true
  rm -f "$ignored"
}
trap 'stop; finish; exit 130' INT TERM
trap finish EXIT

printf -v command '%q ' "$@"
status=0
kube exec -i "$POD" -- setsid --wait bash -c "
  echo \$\$ > /work/tmp/$run.pid
  trap 'rm -f /work/tmp/$run.pid' EXIT
  rm -rf $(printf %q "$remote_out") && mkdir -p $(printf %q "$remote_out")
  export CAC_OUT=$(printf %q "$remote_out")
  export CAC_BOX=1
  export CAC_WORKTREE=$(printf %q "$name")
  # Cada worktree da hashes propios a nuestros crates, y su caché incremental
  # (~1,3 GB por crate) era la mitad de lo que llenaba la caja (07-dic-2026):
  # aquí cada worktree compila pocas veces y no la reaprovecha.
  export CARGO_INCREMENTAL=0
  # Cada worktree compila con su propio envoltorio de rustc: ver la cabecera.
  mkdir -p /work/tmp/rustc-wrap
  ln -sfn /usr/bin/env $(printf %q "/work/tmp/rustc-wrap/$name")
  export RUSTC_WORKSPACE_WRAPPER=$(printf %q "/work/tmp/rustc-wrap/$name")
  cd $(printf %q "$src/$here")
  $command
" || status=$?

if [[ -n "$out" ]]; then
  mkdir -p "$out"
  kube exec "$POD" -- tar -C "$remote_out" -cf - . | tar -C "$out" -xf -
fi
touch_box || true
exit "$status"
