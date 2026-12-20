"""Pruebas de la purga de la caja: python3 -I scripts/box_sweep_test.py"""

import fcntl
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import box_sweep  # noqa: E402

DAY = 86400
# Con el reloj de verdad: un «ahora» fijo por delante de hoy hacía que el atime
# que deja la propia lectura de la purga pareciera de hace semanas, y las
# pruebas pasaban con una purga que en la caja no borraba nada.
KIB = 1 << 10
MIB = 1 << 20
# Lo que cargo 1.100 dejó de verdad en rust-box-0, copiado de allí.
SAMPLE = os.path.join(HERE, "testdata", "box_target_cargo_1_100.txt")


class FakeDisk:
    """Un volumen de `total` bytes en el que sólo ocupa lo que hay bajo root."""

    def __init__(self, root, total):
        self.root, self.total = root, total

    def usage(self):
        used, _ = box_sweep.size_of(self.root, set())
        return used, self.total


def write(path, size, age_days):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as handle:
        handle.write(os.urandom(size))
    t = time.time() - age_days * DAY
    os.utime(path, (t, t))


def sample_paths():
    with open(SAMPLE, encoding="utf-8") as handle:
        return [line.strip() for line in handle if line.strip() and not line.startswith("#")]


def unit_key(rel):
    """La unidad de una ruta de la muestra, o None si no es de ninguna."""
    parts = rel.split("/")
    if len(parts) >= 4 and parts[1] == "build":
        return "/".join(parts[:4])
    if len(parts) >= 3 and parts[1] == "incremental":
        return "/".join(parts[:3])
    return None


class RealLayout(unittest.TestCase):
    """La purga sobre el árbol que deja el cargo de la caja."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.target = os.path.join(self.root, "target")
        os.makedirs(os.path.join(self.root, "tmp"))
        self.paths = sample_paths()
        self.units = sorted({k for k in map(unit_key, self.paths) if k})
        # De la más vieja (90 días) a la más nueva (hoy hace dos horas).
        self.age = {u: (len(self.units) - i) * 2 for i, u in enumerate(self.units)}
        for rel in self.paths:
            key = unit_key(rel)
            size = 64 * KIB if key else 0
            age = self.age[key] if key else 0
            write(os.path.join(self.target, rel), size, age)
        last = self.units[-1]
        self.age[last] = 0
        for here, _, files in os.walk(os.path.join(self.target, last)):
            for f in files:
                os.utime(os.path.join(here, f), (time.time() - 2 * 3600,) * 2)

    def tearDown(self):
        self.tmp.cleanup()

    def present(self):
        return [u for u in self.units if os.path.exists(os.path.join(self.target, u))]

    def used(self):
        return box_sweep.size_of(self.root, set())[0]

    def test_the_sample_is_the_layout_without_fingerprint_or_deps_folders(self):
        self.assertFalse(any(p.startswith("debug/.fingerprint/") or p.startswith("debug/deps/") for p in self.paths))
        self.assertTrue(any(re.match(r"^debug/build/[^/]+/[0-9a-f]{16}/fingerprint/", p) for p in self.paths))
        self.assertTrue(any(re.match(r"^debug/incremental/[a-z_]+-[0-9a-z]{13}/", p) for p in self.paths))

    def test_every_unit_of_the_sample_is_found_with_its_fingerprint_first(self):
        found = box_sweep.units(box_sweep.profiles(self.target))
        rels = sorted(os.path.relpath(paths[-1], self.target) for _, _, paths in found)
        self.assertEqual(rels, self.units)
        for _, _, paths in found:
            if "/build/" in paths[-1]:
                self.assertTrue(paths[0].endswith(os.sep + "fingerprint"), paths)

    def test_over_the_high_mark_the_sweep_leaves_target_under_the_low_mark(self):
        total = self.used() * 100 // 85
        result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total))
        self.assertLess(result.percent, 50)
        self.assertGreater(result.removed, 0)
        left = self.present()
        gone = [u for u in self.units if u not in left]
        self.assertLessEqual(max(self.age[u] for u in left), min(self.age[u] for u in gone),
                             "se borró algo más nuevo que lo que quedó")
        self.assertIn(self.units[-1], left)
        for keep in ("debug/.cargo-lock", "debug/.cargo-build-lock", "debug/cac-mcp"):
            self.assertTrue(os.path.exists(os.path.join(self.target, keep)), keep)
        self.assertFalse(os.path.exists(os.path.join(self.target, "debug/build/accesskit")),
                         "la carpeta vacía del crate se queda")

    def test_a_profile_whose_cargo_lock_is_taken_only_loses_what_is_old_and_it_says_so(self):
        grace_days = 20
        fd = os.open(os.path.join(self.target, "debug", ".cargo-build-lock"), os.O_RDWR)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            total = self.used() * 100 // 85
            result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total), busy_hours=grace_days * 24)
        finally:
            os.close(fd)
        left = self.present()
        gone = [u for u in self.units if u not in left]
        self.assertGreater(len(gone), 0, "a taken lock stops the sweep again")
        self.assertTrue(all(self.age[u] >= grace_days for u in gone), "something younger than the grace was deleted")
        self.assertIn(self.units[-1], left)
        self.assertEqual(result.busy, ["debug"])
        self.assertTrue(any("tiene una compilación en marcha" in line
                            for line in box_sweep.describe(result, 70, busy_hours=grace_days * 24)))

    def test_a_profile_whose_cargo_lock_is_taken_keeps_everything_younger_than_the_grace(self):
        fd = os.open(os.path.join(self.target, "debug", ".cargo-build-lock"), os.O_RDWR)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            total = self.used() * 100 // 85
            result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total), busy_hours=24 * 365)
        finally:
            os.close(fd)
        self.assertEqual(result.removed, 0)
        self.assertEqual(self.present(), self.units)

    def test_what_was_used_in_the_last_hour_is_not_touched_and_it_says_so(self):
        for here, _, files in os.walk(self.target):
            for f in files:
                os.utime(os.path.join(here, f), (time.time() - 20 * 60, time.time() - 3 * DAY))
        total = self.used() * 100 // 85
        result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total))
        self.assertEqual(result.removed, 0)
        self.assertEqual(self.present(), self.units)
        self.assertEqual(result.recent, len(self.units))
        self.assertTrue(any("usadas en los últimos 60 minutos" in line for line in box_sweep.describe(result, 70)))


def old_unit(profile, name, digest, size, age_days):
    """Una unidad del layout viejo: huella, salida en deps y build script."""
    write(os.path.join(profile, ".fingerprint", f"{name}-{digest}", f"lib-{name}"), 4096, age_days)
    write(os.path.join(profile, "deps", f"lib{name}-{digest}.rlib"), size, age_days)
    write(os.path.join(profile, "build", f"{name}-{digest}", "out", "gen.rs"), 4096, age_days)


def old_unit_files(profile, digest):
    found = []
    for sub in box_sweep.OLD_UNIT_DIRS:
        found += [n for n in box_sweep.listdir(os.path.join(profile, sub)) if digest in n]
    return found


class Sweep(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.profile = os.path.join(self.root, "target", "debug")
        os.makedirs(os.path.join(self.root, "tmp"))

    def tearDown(self):
        self.tmp.cleanup()

    def run_sweep(self, total, keep="", stale_days=14, now=None):
        return box_sweep.sweep(self.root, keep, 70, 50, stale_days, FakeDisk(self.root, total), now=now)

    def test_below_the_high_mark_nothing_is_touched(self):
        old_unit(self.profile, "old", "a" * 16, 4 * MIB, 90)
        old_unit(self.profile, "new", "b" * 16, 4 * MIB, 0)
        # ~8 MiB en 13: 62 %, por encima del bajo pero no del alto.
        result = self.run_sweep(total=13 * MIB)
        self.assertEqual(result.removed, 0)
        self.assertTrue(old_unit_files(self.profile, "a" * 16))

    def test_the_old_layout_is_still_swept_least_recently_used_first(self):
        old_unit(self.profile, "oldest", "1" * 16, 4 * MIB, 30)
        old_unit(self.profile, "older", "2" * 16, 4 * MIB, 20)
        old_unit(self.profile, "recent", "3" * 16, 4 * MIB, 1)
        old_unit(self.profile, "today", "4" * 16, 4 * MIB, 0.5)
        # ~16,1 MiB en 20 MiB: 80 %. Bajar del 50 % pide quitar dos.
        result = self.run_sweep(total=20 * MIB)
        self.assertEqual(result.removed, 2)
        self.assertLess(result.percent, 50)
        self.assertEqual(old_unit_files(self.profile, "1" * 16), [], "la más vieja sigue ahí")
        self.assertEqual(old_unit_files(self.profile, "2" * 16), [])
        self.assertEqual(len(old_unit_files(self.profile, "3" * 16)), 3, "se borró algo usado ayer")
        self.assertEqual(len(old_unit_files(self.profile, "4" * 16)), 3, "se borró lo de hoy")

    def test_a_unit_counts_as_used_when_cargo_read_its_fingerprint(self):
        old_unit(self.profile, "readtoday", "5" * 16, 4 * MIB, 40)
        old_unit(self.profile, "idle", "6" * 16, 4 * MIB, 10)
        fp = os.path.join(self.profile, ".fingerprint", "readtoday-" + "5" * 16, "lib-readtoday")
        os.utime(fp, (time.time() - 2 * 3600, time.time() - 40 * DAY))
        self.run_sweep(total=11 * MIB)
        self.assertEqual(old_unit_files(self.profile, "6" * 16), [])
        self.assertEqual(len(old_unit_files(self.profile, "5" * 16)), 3)

    def test_every_profile_is_swept_also_a_cross_target(self):
        musl = os.path.join(self.root, "target", "x86_64-unknown-linux-musl", "release")
        old_unit(musl, "static", "7" * 16, 8 * MIB, 50)
        old_unit(self.profile, "fresh", "8" * 16, 4 * MIB, 0.5)
        self.run_sweep(total=14 * MIB)
        self.assertEqual(old_unit_files(musl, "7" * 16), [])
        self.assertTrue(old_unit_files(self.profile, "8" * 16))

    def test_copies_of_worktrees_nobody_uses_are_dropped_and_the_caller_is_kept(self):
        for name, age in (("gone", 30), ("mine", 30), ("busy", 2)):
            write(os.path.join(self.root, "src", name, "Cargo.toml"), 10, age)
            os.utime(os.path.join(self.root, "src", name), (time.time() - age * DAY,) * 2)
            write(os.path.join(self.root, "out", name, "shot.png"), 10, age)
        now = time.time()
        result = self.run_sweep(total=100 * MIB, keep="mine", now=now)
        self.assertEqual(result.dropped, ["gone"])
        self.assertFalse(os.path.exists(os.path.join(self.root, "src", "gone")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "out", "gone")))
        self.assertTrue(os.path.exists(os.path.join(self.root, "src", "busy")))
        mine = os.path.join(self.root, "src", "mine")
        self.assertEqual(os.stat(mine).st_mtime, now, "la copia que llama no queda marcada como usada")

    def test_go_and_bun_caches_are_swept_lru_and_readonly_gomod_is_removed(self):
        go_old = os.path.join(self.root, "cache", "go-build", "aa", "deadbeef-d")
        go_new = os.path.join(self.root, "cache", "go-build", "bb", "cafebabe-d")
        bun_old = os.path.join(self.root, "cache", "bun", "oldpkg.npm")
        bun_scoped_new = os.path.join(self.root, "cache", "bun", "@scope", "fresh@1.0.0", "pkg.tgz")
        gomod_old_dir = os.path.join(self.root, "cache", "go-mod", "example.com", "mod@v1.0.0")
        gomod_old_file = os.path.join(gomod_old_dir, "go.mod")

        write(go_old, 4 * MIB, 30)
        write(go_new, 4 * MIB, 0)
        write(bun_old, 4 * MIB, 20)
        write(bun_scoped_new, 4 * MIB, 0)
        write(gomod_old_file, 4 * MIB, 25)
        os.chmod(gomod_old_file, 0o444)
        os.chmod(gomod_old_dir, 0o555)
        try:
            # ~20 MiB used in 22 MiB -> 90% > 70% high mark; goal 11 MiB -> 3 oldest removed.
            result = self.run_sweep(total=22 * MIB)
        finally:
            if os.path.exists(gomod_old_dir):
                os.chmod(gomod_old_dir, 0o755)
        self.assertEqual(result.cache_removed, 3)
        self.assertLess(result.percent, 50)
        self.assertFalse(os.path.exists(go_old))
        self.assertFalse(os.path.exists(bun_old))
        self.assertFalse(os.path.exists(gomod_old_dir))
        self.assertTrue(os.path.exists(go_new))
        self.assertTrue(os.path.exists(bun_scoped_new))

    def test_reap_stale_pg_removes_dead_clusters_and_keeps_live_ones(self):
        pg_base = os.path.join(self.root, "shm")
        dead_dir = os.path.join(pg_base, "cac-pg-wt1.dead01")
        live_dir = os.path.join(pg_base, "cac-pg-wt2.live01")
        write(os.path.join(dead_dir, "data", "postmaster.pid"), 16, 0)
        with open(os.path.join(dead_dir, "data", "postmaster.pid"), "w", encoding="utf-8") as handle:
            handle.write("999999\n")
        write(os.path.join(live_dir, "data", "postmaster.pid"), 16, 0)
        with open(os.path.join(live_dir, "data", "postmaster.pid"), "w", encoding="utf-8") as handle:
            handle.write(f"{os.getpid()}\n")
        box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, 100 * MIB), now=time.time(), pg_dirs=[pg_base])
        self.assertFalse(os.path.exists(dead_dir))
        self.assertTrue(os.path.exists(live_dir))


STRICT_ENV = "BOX_SWEEP_STRICTATIME"


def age_tree(root, days):
    """Envejece ficheros y directorios, con atime igual a mtime: así también
    `relatime` pone al día el atime de un directorio al listarlo."""
    t = time.time() - days * DAY
    every = []
    for here, dirs, files in os.walk(root):
        every.append(here)
        every += [os.path.join(here, n) for n in dirs + files]
    for p in reversed(every):
        os.utime(p, (t, t), follow_symlinks=False)


class OwnReadsAreNotUse(unittest.TestCase):
    """Lo que la purga lista para mirar no cuenta como uso. En un sistema de
    ficheros que apunta atimes (el volumen de la caja monta con
    `strictatime`), contar el directorio dejaba cada unidad «usada hace 0 s»."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.target = os.path.join(self.root, "target")
        profile = os.path.join(self.target, "debug")
        os.makedirs(os.path.join(self.root, "tmp"))
        write(os.path.join(profile, ".cargo-lock"), 0, 0)
        self.units = []
        for i in range(8):
            unit = os.path.join(profile, "build", f"crate{i}", f"{i:016x}")
            write(os.path.join(unit, "fingerprint", "lib-crate"), 4 * KIB, 0)
            write(os.path.join(unit, "out", "lib.rlib"), 256 * KIB, 0)
            self.units.append(unit)
        age_tree(self.target, 30)

    def tearDown(self):
        self.tmp.cleanup()

    def sweep_at(self, percent):
        used = box_sweep.size_of(self.root, set())[0]
        return box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, used * 100 // percent))

    def test_two_sweeps_in_a_row_keep_purging_what_is_old(self):
        # Sin esto la prueba no vería nada: listar tiene que mover el atime. Con
        # `noatime` (el /tmp de más de una máquina) sólo cuenta la del tmpfs.
        probe = os.path.join(self.target, "debug", "build")
        before = os.lstat(probe).st_atime
        os.listdir(probe)
        if os.lstat(probe).st_atime < before + DAY:
            self.assertFalse(os.environ.get(STRICT_ENV), "el tmpfs con strictatime no apunta atimes")
            self.skipTest("este sistema de ficheros no apunta atimes")
        first = self.sweep_at(85)
        self.assertGreater(first.removed, 0)
        self.assertEqual(first.recent, 0, "la primera pasada tomó su propia lectura por uso")
        self.assertTrue([u for u in self.units if os.path.exists(u)])
        second = self.sweep_at(85)
        self.assertGreater(second.removed, 0)
        self.assertEqual(second.recent, 0, "la segunda pasada tomó la lectura de la primera por uso")

    def test_on_a_filesystem_mounted_with_strictatime(self):
        if os.environ.get(STRICT_ENV):
            self.skipTest("ya estamos dentro")
        unshare = shutil.which("unshare")
        if not unshare or subprocess.run([unshare, "-rm", "true"], capture_output=True).returncode:
            self.skipTest("no se puede montar un tmpfs aquí (unshare -rm)")
        with tempfile.TemporaryDirectory() as mnt:
            script = 'mount -t tmpfs -o strictatime none "$1" && TMPDIR="$1" exec "$2" -I "$3" OwnReadsAreNotUse'
            run = subprocess.run(
                [unshare, "-rm", "sh", "-c", script, "sh", mnt, sys.executable, os.path.abspath(__file__)],
                env={**os.environ, STRICT_ENV: "1"}, capture_output=True, text=True,
            )
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("OK (skipped=1)", run.stderr, "dentro del tmpfs se saltó la de las dos pasadas")


class RemoteSh(unittest.TestCase):
    def setUp(self):
        with open(os.path.join(HERE, "remote.sh"), encoding="utf-8") as handle:
            self.text = handle.read()

    def test_every_run_sweeps_the_box_before_syncing(self):
        call = self.text.find('python3 - --root /work --keep "$name" <"$scripts_dir/box_sweep.py"')
        self.assertGreater(call, 0, "remote.sh ya no purga la caja")
        self.assertLess(call, self.text.find("rsync -a"), "la purga va después de copiar el árbol")

    def test_the_box_is_swept_again_while_a_run_is_going(self):
        beat = self.text[self.text.index("while sleep 300"):self.text.index("beat=$!")]
        self.assertIn("box_sweep.py", beat, "the heartbeat no longer sweeps")
        self.assertIn("n % 12 == 0", beat, "the sweep is not hourly")

    def test_builds_in_the_box_are_not_incremental(self):
        self.assertIn("export CARGO_INCREMENTAL=0", self.text)

    def test_remote_sync_excludes_node_modules_and_supports_available_probe(self):
        rsync_line = next(l for l in self.text.splitlines() if l.startswith("rsync "))
        self.assertIn("--exclude=node_modules", rsync_line)
        self.assertIn("--available)", self.text)
        self.assertIn("--full-gate-available)", self.text)
        self.assertIn("CAC_REQUIRE_FULL_GATE", self.text)
        self.assertIn("CAC_WORKTREE", self.text)
        self.assertIn("/dev/shm/cac-pg-", self.text)


if __name__ == "__main__":
    unittest.main()
