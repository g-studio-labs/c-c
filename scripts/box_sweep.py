"""Purga la caché de la caja de compilación (`rust-box`) antes de cada corrida.

La corre `remote.sh` dentro de la caja, pasada por la entrada estándar (la
caja sólo tiene lo que trae cada worktree, y éste puede ser de una rama
vieja). Hace tres cosas:

1. Marca la copia del worktree que la llama como usada.
2. Borra las copias (`/work/src`, `/work/out` y su envoltorio de rustc) de los
   worktrees que nadie ha usado en `--stale-days` días: los worktrees se borran
   aquí y allá se quedaban para siempre.
3. Si el volumen pasa de `--high` %, borra de `target/` lo que hace más tiempo
   que nadie usa, unidad por unidad, hasta bajar de `--low` %.

`target/` es uno para todos los worktrees, y cada uno compila los crates del
workspace con su propio hash (ver la cabecera de `remote.sh`): crece con cada
worktree nuevo y nada lo encogía. Llegó a 272 GB y llenó el disco de gstd el
28-nov-2026 (command-and-control-580). El tope de verdad es el volumen, de
tamaño fijo; esto es lo que hace que la caja no se quede sin sitio al llegar.

Qué es una unidad depende del cargo. El de la caja (1.100) deja cada una en
`<perfil>/build/<crate>/<hash>/` con su huella dentro (`fingerprint/`), y no
hay `.fingerprint/` ni `deps/` en el perfil; la primera versión de esta purga
buscaba ese layout viejo y en la caja real no encontraba nada (la muestra que
guarda la prueba está copiada de allí, `testdata/`). El viejo se sigue
entendiendo: unidades con el mismo hash de 16 hex en `.fingerprint/`, `deps/`,
`build/` y `examples/`. En los dos, cada carpeta de `incremental/`
(`<crate>-<13 en base 36>`, que no es el hash de la unidad) es una unidad
aparte: borrarla sólo hace que ese crate se recompile entero.

Se borra la huella primero, para que un corte a medias deje algo que cargo
recompila y no algo que da por bueno. La última vez que se usó una unidad es
el `atime` o `mtime` más reciente de sus ficheros regulares (nunca de sus
directorios, que esta misma purga lista): cargo lee la huella en cada
build, también en uno que no recompila nada (el volumen se monta con
`strictatime` para eso).

Lo que una compilación puede estar usando no se toca, y se dice:
- un perfil cuyo candado de cargo (`.cargo-lock`, `.cargo-build-lock`,
  `.cargo-artifact-lock`) tiene alguien: sólo se borra de él lo que lleva más
  de `--busy-hours` horas sin usarse. Con varios builders el candado casi
  nunca está libre, y saltarse el perfil entero dejaba la purga sin actuar
  nunca (07-dic-2026). Los perfiles libres se toman mientras se purgan, así
  que un cargo que arranca en ese rato espera;
- una unidad usada en los últimos `--recent-minutes` minutos.
"""

import argparse
import fcntl
import os
import re
import shutil
import stat
import sys
import time
from dataclasses import dataclass, field

OLD_HASHED = re.compile(r"^(?:.*)-([0-9a-f]{16})(?:\..*)?$")
HASH_DIR = re.compile(r"^[0-9a-f]{16}$")
OLD_UNIT_DIRS = (".fingerprint", "deps", "build", "examples")
CARGO_LOCKS = (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock")
DAY = 86400


def say(message):
    print(f"remote.sh: {message}", file=sys.stderr)


class Disk:
    """Lo ocupado y el total del volumen, en bytes."""

    def __init__(self, path):
        self.path = path

    def usage(self):
        st = os.statvfs(self.path)
        total = st.f_blocks * st.f_frsize
        return total - st.f_bavail * st.f_frsize, total


def size_of(path, seen):
    """Bytes en disco de un fichero o un árbol, sin contar dos veces un enlace
    duro (cargo sube los binarios al perfil con uno), y su último uso.

    El último uso sale sólo de ficheros regulares, y con `lstat`, que no los
    abre. El atime de un directorio lo cambia cualquiera que lo liste, esta
    purga la primera: contándolo, cada unidad salía «usada hace 0 s» en la
    misma pasada que la miraba y nunca se borraba nada."""
    total, newest = 0, 0.0
    stack = [path]
    while stack:
        p = stack.pop()
        try:
            st = os.lstat(p)
        except FileNotFoundError:
            continue
        if stat.S_ISDIR(st.st_mode):
            try:
                stack.extend(os.path.join(p, e) for e in os.listdir(p))
            except OSError:
                pass
            continue
        if stat.S_ISREG(st.st_mode):
            newest = max(newest, st.st_atime, st.st_mtime)
        if (st.st_dev, st.st_ino) not in seen:
            seen.add((st.st_dev, st.st_ino))
            total += st.st_blocks * 512
    return total, newest


def is_profile(path):
    return any(os.path.exists(os.path.join(path, n)) for n in CARGO_LOCKS + (".fingerprint",))


def profiles(target):
    """Las carpetas de perfil (`target/debug`, `target/<triple>/release`…)."""
    found = []
    for here, dirs, _ in os.walk(target):
        if here != target and is_profile(here):
            found.append(here)
            dirs[:] = []
        elif here.count(os.sep) - target.count(os.sep) >= 2:
            dirs[:] = []
    return found


def listdir(path):
    try:
        return os.listdir(path)
    except OSError:
        return []


def profile_units(profile):
    """Las unidades de un perfil, cada una como [rutas, la huella primero]."""
    found = []
    build = os.path.join(profile, "build")
    for crate in listdir(build):
        crate_dir = os.path.join(build, crate)
        for digest in listdir(crate_dir):
            unit_dir = os.path.join(crate_dir, digest)
            if HASH_DIR.match(digest) and os.path.isdir(unit_dir):
                found.append([os.path.join(unit_dir, "fingerprint"), unit_dir])
    groups = {}
    for sub in OLD_UNIT_DIRS:
        folder = os.path.join(profile, sub)
        for name in listdir(folder):
            match = OLD_HASHED.match(name)
            if match:
                groups.setdefault(match.group(1), []).append(os.path.join(folder, name))
    for paths in groups.values():
        paths.sort(key=lambda p: os.sep + ".fingerprint" + os.sep not in p)
        found.append(paths)
    incremental = os.path.join(profile, "incremental")
    for name in listdir(incremental):
        path = os.path.join(incremental, name)
        if os.path.isdir(path):
            found.append([path])
    return found


def units(profile_dirs):
    """[(último uso, bytes, [rutas])] de esos perfiles, de la más vieja a la
    más nueva."""
    seen = set()
    out = []
    for profile in profile_dirs:
        for paths in profile_units(profile):
            size, newest = 0, 0.0
            for p in paths:
                s, n = size_of(p, seen)
                size += s
                newest = max(newest, n)
            out.append((newest, size, paths))
    out.sort(key=lambda u: u[0])
    return out


def take_profile(profile):
    """Toma los candados de cargo del perfil sin esperar. Devuelve los
    descriptores, o None si alguno lo tiene otro (una compilación en marcha)."""
    held = []
    for name in CARGO_LOCKS:
        try:
            fd = os.open(os.path.join(profile, name), os.O_RDWR)
        except OSError:
            continue
        held.append(fd)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            release(held)
            return None
    return held


def release(held):
    for fd in held:
        os.close(fd)


def remove(path):
    try:
        if os.path.isdir(path) and not os.path.islink(path):
            shutil.rmtree(path, ignore_errors=True)
        else:
            os.unlink(path)
    except FileNotFoundError:
        pass


def drop_stale_copies(root, keep, stale_days, now):
    src = os.path.join(root, "src")
    mine = os.path.join(src, keep) if keep else None
    if mine and os.path.isdir(mine):
        os.utime(mine, (now, now))
    dropped = []
    for name in listdir(src):
        path = os.path.join(src, name)
        if not os.path.isdir(path):
            continue
        if now - os.stat(path).st_mtime < stale_days * DAY:
            continue
        for p in (path, os.path.join(root, "out", name), os.path.join(root, "tmp", "rustc-wrap", name)):
            remove(p)
        dropped.append(name)
    return dropped


@dataclass
class Result:
    dropped: list = field(default_factory=list)
    removed: int = 0
    freed: int = 0
    percent: int = 0
    recent: int = 0
    busy: list = field(default_factory=list)


def sweep(root, keep, high, low, stale_days, disk, now=None, recent_minutes=60, busy_hours=6):
    now = time.time() if now is None else now
    result = Result(dropped=drop_stale_copies(root, keep, stale_days, now))
    used, total = disk.usage()
    result.percent = used * 100 // max(total, 1)
    if total == 0 or used * 100 < high * total:
        return result
    target = os.path.join(root, "target")
    taken = {}
    for profile in profiles(target):
        held = take_profile(profile)
        if held is None:
            result.busy.append(os.path.relpath(profile, target))
        else:
            taken[profile] = held
    try:
        goal = low * total // 100
        # A build holding the lock only keeps what it touched lately: it reads
        # the fingerprint of every unit it uses when it starts.
        candidates = [(u, recent_minutes * 60) for u in units(list(taken))]
        candidates += [(u, busy_hours * 3600) for u in units([os.path.join(target, b) for b in result.busy])]
        candidates.sort(key=lambda c: c[0][0])
        for (newest, size, paths), grace in candidates:
            if used - result.freed <= goal:
                break
            if now - newest < grace:
                result.recent += 1
                continue
            for p in paths:
                remove(p)
            parent = os.path.dirname(paths[-1])
            if os.path.basename(os.path.dirname(parent)) == "build":
                try:
                    os.rmdir(parent)
                except OSError:
                    pass
            result.freed += size
            result.removed += 1
    finally:
        for held in taken.values():
            release(held)
    used, total = disk.usage()
    result.percent = used * 100 // total
    return result


def describe(result, high, recent_minutes=60, busy_hours=6):
    lines = []
    if result.dropped:
        lines.append(f"borré las copias de {len(result.dropped)} worktrees sin uso: {', '.join(sorted(result.dropped))}")
    if result.busy:
        lines.append(
            f"{', '.join(sorted(result.busy))} de target/ tiene una compilación en marcha: "
            f"sólo borré lo que lleva más de {busy_hours} h sin uso"
        )
    if result.recent:
        lines.append(f"no toqué {result.recent} unidades de target/ usadas en los últimos {recent_minutes} minutos")
    if result.removed:
        lines.append(
            f"purgué {result.removed} unidades viejas de target/ ({result.freed / 2**30:.1f} GiB); "
            f"el volumen queda al {result.percent}%"
        )
    if result.percent >= high:
        lines.append(f"AVISO: el volumen de la caja está al {result.percent}% y no queda nada que se pueda purgar")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default="/work")
    parser.add_argument("--keep", default="")
    parser.add_argument("--high", type=int, default=70)
    parser.add_argument("--low", type=int, default=50)
    parser.add_argument("--stale-days", type=int, default=14)
    parser.add_argument("--recent-minutes", type=int, default=60)
    parser.add_argument("--busy-hours", type=int, default=6)
    args = parser.parse_args(argv)

    # Dos corridas que empiezan a la vez no purgan dos veces: la segunda sigue.
    os.makedirs(os.path.join(args.root, "tmp"), exist_ok=True)
    lock = open(os.path.join(args.root, "tmp", ".sweep.lock"), "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return 0

    result = sweep(
        args.root, args.keep, args.high, args.low, args.stale_days, Disk(args.root),
        recent_minutes=args.recent_minutes, busy_hours=args.busy_hours,
    )
    for line in describe(result, args.high, args.recent_minutes, args.busy_hours):
        say(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
