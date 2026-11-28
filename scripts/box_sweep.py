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

Una unidad es todo lo que cargo deja con el mismo hash en un perfil
(`.fingerprint/`, `build/`, `deps/`, `incremental/`): se borra entera, la huella
primero, para que un corte a medias deje algo que cargo recompila y no algo
que da por bueno. La última vez que se usó es el `atime` más reciente de sus
ficheros: cargo lee la huella de cada unidad en cada build, también en uno que
no recompila nada.
"""

import argparse
import fcntl
import os
import re
import shutil
import sys
import time

HASHED = re.compile(r"^(?:.*)-([0-9a-f]{16})(?:\..*)?$")
UNIT_DIRS = (".fingerprint", "build", "deps", "incremental", "examples")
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
    duro (cargo sube los binarios de `deps/` con uno)."""
    total, newest = 0, 0.0
    stack = [path]
    while stack:
        p = stack.pop()
        try:
            st = os.lstat(p)
        except FileNotFoundError:
            continue
        newest = max(newest, st.st_atime, st.st_mtime)
        if os.path.isdir(p) and not os.path.islink(p):
            try:
                stack.extend(os.path.join(p, e) for e in os.listdir(p))
            except OSError:
                pass
            continue
        if (st.st_dev, st.st_ino) not in seen:
            seen.add((st.st_dev, st.st_ino))
            total += st.st_blocks * 512
    return total, newest


def profiles(target):
    """Las carpetas de perfil (`target/debug`, `target/<triple>/release`…):
    las que tienen `.fingerprint`."""
    found = []
    for depth_root, dirs, _ in os.walk(target):
        if ".fingerprint" in dirs:
            found.append(depth_root)
            dirs[:] = []
        elif depth_root.count(os.sep) - target.count(os.sep) >= 2:
            dirs[:] = []
    return found


def units(target):
    """[(último uso, bytes, [rutas, la huella primero])], de la más vieja a la
    más nueva."""
    seen = set()
    out = []
    for profile in profiles(target):
        groups = {}
        for sub in UNIT_DIRS:
            folder = os.path.join(profile, sub)
            try:
                names = os.listdir(folder)
            except OSError:
                continue
            for name in names:
                match = HASHED.match(name)
                if match:
                    groups.setdefault(match.group(1), []).append(os.path.join(folder, name))
        for paths in groups.values():
            paths.sort(key=lambda p: os.sep + ".fingerprint" + os.sep not in p)
            size, newest = 0, 0.0
            for p in paths:
                s, n = size_of(p, seen)
                size += s
                newest = max(newest, n)
            out.append((newest, size, paths))
    out.sort(key=lambda u: u[0])
    return out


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
    try:
        names = os.listdir(src)
    except OSError:
        return dropped
    for name in names:
        path = os.path.join(src, name)
        if not os.path.isdir(path):
            continue
        if now - os.stat(path).st_mtime < stale_days * DAY:
            continue
        for p in (path, os.path.join(root, "out", name), os.path.join(root, "tmp", "rustc-wrap", name)):
            remove(p)
        dropped.append(name)
    return dropped


def sweep(root, keep, high, low, stale_days, disk, now=None):
    """Devuelve (copias borradas, unidades borradas, bytes liberados, % al
    acabar)."""
    now = time.time() if now is None else now
    dropped = drop_stale_copies(root, keep, stale_days, now)
    used, total = disk.usage()
    if total == 0 or used * 100 < high * total:
        return dropped, 0, 0, used * 100 // max(total, 1)
    goal = low * total // 100
    freed = removed = 0
    for _, size, paths in units(os.path.join(root, "target")):
        if used - freed <= goal:
            break
        for p in paths:
            remove(p)
        freed += size
        removed += 1
    used, total = disk.usage()
    return dropped, removed, freed, used * 100 // total


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default="/work")
    parser.add_argument("--keep", default="")
    parser.add_argument("--high", type=int, default=70)
    parser.add_argument("--low", type=int, default=50)
    parser.add_argument("--stale-days", type=int, default=14)
    args = parser.parse_args(argv)

    # Dos corridas que empiezan a la vez no purgan dos veces: la segunda sigue.
    lock = open(os.path.join(args.root, "tmp", ".sweep.lock"), "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return 0

    dropped, removed, freed, percent = sweep(
        args.root, args.keep, args.high, args.low, args.stale_days, Disk(args.root)
    )
    if dropped:
        say(f"borré las copias de {len(dropped)} worktrees sin uso: {', '.join(sorted(dropped))}")
    if removed:
        say(f"purgué {removed} unidades viejas de target/ ({freed / 2**30:.1f} GiB); el volumen queda al {percent}%")
    if percent >= args.high:
        say(f"AVISO: el volumen de la caja está al {percent}% y no queda nada viejo que purgar")
    return 0


if __name__ == "__main__":
    sys.exit(main())
