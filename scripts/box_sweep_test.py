"""Pruebas de la purga de la caja: python3 -I scripts/box_sweep_test.py"""

import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import box_sweep  # noqa: E402

DAY = 86400
NOW = 1_800_000_000
MIB = 1 << 20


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


def unit(profile, name, digest, size, age_days):
    """Una unidad como la deja cargo: huella, salida en deps y build script."""
    write(os.path.join(profile, ".fingerprint", f"{name}-{digest}", f"lib-{name}"), 4096, age_days)
    write(os.path.join(profile, "deps", f"lib{name}-{digest}.rlib"), size, age_days)
    write(os.path.join(profile, "build", f"{name}-{digest}", "out", "gen.rs"), 4096, age_days)


def unit_files(profile, digest):
    found = []
    for sub in box_sweep.UNIT_DIRS:
        folder = os.path.join(profile, sub)
        if os.path.isdir(folder):
            found += [n for n in os.listdir(folder) if digest in n]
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
        unit(self.profile, "old", "a" * 16, 4 * MIB, 90)
        unit(self.profile, "new", "b" * 16, 4 * MIB, 0)
        # ~8 MiB en 13: 62 %, por encima del bajo pero no del alto.
        _, removed, _, _ = self.run_sweep(total=13 * MIB)
        self.assertEqual(removed, 0)
        self.assertTrue(unit_files(self.profile, "a" * 16))

    def test_over_the_high_mark_the_least_recently_used_go_first_until_under_the_low_mark(self):
        unit(self.profile, "oldest", "1" * 16, 4 * MIB, 30)
        unit(self.profile, "older", "2" * 16, 4 * MIB, 20)
        unit(self.profile, "recent", "3" * 16, 4 * MIB, 1)
        unit(self.profile, "today", "4" * 16, 4 * MIB, 0)
        # ~16,1 MiB en 20 MiB: 80 %. Bajar del 50 % pide quitar dos.
        _, removed, _, percent = self.run_sweep(total=20 * MIB)
        self.assertEqual(removed, 2)
        self.assertLess(percent, 50)
        self.assertEqual(unit_files(self.profile, "1" * 16), [], "la más vieja sigue ahí")
        self.assertEqual(unit_files(self.profile, "2" * 16), [])
        self.assertEqual(len(unit_files(self.profile, "3" * 16)), 3, "se borró algo usado ayer")
        self.assertEqual(len(unit_files(self.profile, "4" * 16)), 3, "se borró lo de hoy")

    def test_a_unit_counts_as_used_when_cargo_read_its_fingerprint(self):
        unit(self.profile, "readtoday", "5" * 16, 4 * MIB, 40)
        unit(self.profile, "idle", "6" * 16, 4 * MIB, 10)
        fp = os.path.join(self.profile, ".fingerprint", "readtoday-" + "5" * 16, "lib-readtoday")
        os.utime(fp, (NOW, NOW - 40 * DAY))
        self.run_sweep(total=11 * MIB)
        self.assertEqual(unit_files(self.profile, "6" * 16), [])
        self.assertEqual(len(unit_files(self.profile, "5" * 16)), 3)

    def test_every_profile_is_swept_also_a_cross_target(self):
        musl = os.path.join(self.root, "target", "x86_64-unknown-linux-musl", "release")
        unit(musl, "static", "7" * 16, 8 * MIB, 50)
        unit(self.profile, "fresh", "8" * 16, 4 * MIB, 0)
        self.run_sweep(total=14 * MIB)
        self.assertEqual(unit_files(musl, "7" * 16), [])
        self.assertTrue(unit_files(self.profile, "8" * 16))

    def test_copies_of_worktrees_nobody_uses_are_dropped_and_the_caller_is_kept(self):
        for name, age in (("gone", 30), ("mine", 30), ("busy", 2)):
            write(os.path.join(self.root, "src", name, "Cargo.toml"), 10, age)
            os.utime(os.path.join(self.root, "src", name), (NOW - age * DAY, NOW - age * DAY))
            write(os.path.join(self.root, "out", name, "shot.png"), 10, age)
        dropped, _, _, _ = self.run_sweep(total=100 * MIB, keep="mine")
        self.assertEqual(dropped, ["gone"])
        self.assertFalse(os.path.exists(os.path.join(self.root, "src", "gone")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "out", "gone")))
        self.assertTrue(os.path.exists(os.path.join(self.root, "src", "busy")))
        mine = os.path.join(self.root, "src", "mine")
        self.assertEqual(os.stat(mine).st_mtime, NOW, "la copia que llama no queda marcada como usada")


class RemoteSh(unittest.TestCase):
    def test_every_run_sweeps_the_box_before_syncing(self):
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "remote.sh"), encoding="utf-8") as handle:
            text = handle.read()
        call = text.find('python3 - --root /work --keep "$name" <"$scripts_dir/box_sweep.py"')
        self.assertGreater(call, 0, "remote.sh ya no purga la caja")
        self.assertLess(call, text.find("rsync -a"), "la purga va después de copiar el árbol")


if __name__ == "__main__":
    unittest.main()
