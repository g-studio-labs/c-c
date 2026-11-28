"""Pruebas de la purga de la caja: python3 -I scripts/box_sweep_test.py"""

import fcntl
import os
import re
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import box_sweep  # noqa: E402

DAY = 86400
NOW = 1_800_000_000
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
    t = NOW - age_days * DAY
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
                os.utime(os.path.join(here, f), (NOW - 2 * 3600, NOW - 2 * 3600))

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
        result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total), now=NOW)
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

    def test_a_profile_whose_cargo_lock_is_taken_is_not_touched_and_it_says_so(self):
        fd = os.open(os.path.join(self.target, "debug", ".cargo-build-lock"), os.O_RDWR)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            total = self.used() * 100 // 85
            result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total), now=NOW)
        finally:
            os.close(fd)
        self.assertEqual(result.removed, 0)
        self.assertEqual(self.present(), self.units)
        self.assertEqual(result.busy, ["debug"])
        self.assertTrue(any("una compilación lo tiene tomado" in line for line in box_sweep.describe(result, 70)))

    def test_what_was_used_in_the_last_hour_is_not_touched_and_it_says_so(self):
        for here, _, files in os.walk(self.target):
            for f in files:
                os.utime(os.path.join(here, f), (NOW - 20 * 60, NOW - 3 * DAY))
        total = self.used() * 100 // 85
        result = box_sweep.sweep(self.root, "", 70, 50, 14, FakeDisk(self.root, total), now=NOW)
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

    def run_sweep(self, total, keep="", stale_days=14):
        return box_sweep.sweep(self.root, keep, 70, 50, stale_days, FakeDisk(self.root, total), now=NOW)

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
        os.utime(fp, (NOW - 2 * 3600, NOW - 40 * DAY))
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
            os.utime(os.path.join(self.root, "src", name), (NOW - age * DAY, NOW - age * DAY))
            write(os.path.join(self.root, "out", name, "shot.png"), 10, age)
        result = self.run_sweep(total=100 * MIB, keep="mine")
        self.assertEqual(result.dropped, ["gone"])
        self.assertFalse(os.path.exists(os.path.join(self.root, "src", "gone")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "out", "gone")))
        self.assertTrue(os.path.exists(os.path.join(self.root, "src", "busy")))
        mine = os.path.join(self.root, "src", "mine")
        self.assertEqual(os.stat(mine).st_mtime, NOW, "la copia que llama no queda marcada como usada")


class RemoteSh(unittest.TestCase):
    def test_every_run_sweeps_the_box_before_syncing(self):
        with open(os.path.join(HERE, "remote.sh"), encoding="utf-8") as handle:
            text = handle.read()
        call = text.find('python3 - --root /work --keep "$name" <"$scripts_dir/box_sweep.py"')
        self.assertGreater(call, 0, "remote.sh ya no purga la caja")
        self.assertLess(call, text.find("rsync -a"), "la purga va después de copiar el árbol")


if __name__ == "__main__":
    unittest.main()
