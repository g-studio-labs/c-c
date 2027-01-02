#!/usr/bin/env python3
"""build.sh con un cargo de mentira, sin NDK ni compilar.

    python3 -I mobile/scripts/build_test.py
"""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

BUILD = Path(__file__).resolve().parent / "build.sh"
# cc-rs corre el compilador desde la carpeta de cada crate, no desde la de
# quien llamó a cargo: se comprueba desde otra.
FAKE_CARGO = """#!/bin/sh
cd / && test -x "$CC_aarch64_linux_android" || { echo "CC no se encuentra: $CC_aarch64_linux_android" >&2; exit 1; }
test -x "$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER" || { echo "linker no se encuentra" >&2; exit 1; }
cd "$CRATE_DIR" && mkdir -p "$TARGET/aarch64-linux-android/release" && cd "$TARGET/aarch64-linux-android/release"
from="$CRATE_DIR"
echo run >>"$SCRATCH/runs"
[ "$(wc -l <"$SCRATCH/runs")" -gt "$OTHERS" ] || from=/work/src/other-branch/mobile
echo "library of $from" >libcac_mobile.so
echo "libcac_mobile.so: $from/src/lib.rs" >libcac_mobile.d
"""


class BuildTest(unittest.TestCase):
    def build(self, target_dir, others=0):
        with tempfile.TemporaryDirectory() as scratch:
            cargo = Path(scratch) / "cargo"
            cargo.write_text(FAKE_CARGO)
            cargo.chmod(0o755)
            env = {key: value for key, value in os.environ.items() if key != "CARGO_TARGET_DIR"}
            env |= {"PATH": f"{scratch}:{env['PATH']}", "CAC_OUT": f"{scratch}/out", "CRATE_DIR": str(BUILD.parent.parent), "SCRATCH": scratch, "OTHERS": str(others)}
            env["TARGET"] = "target"
            if target_dir:
                target = str(Path(scratch) / target_dir)
                env |= {"CARGO_TARGET_DIR": target, "TARGET": target}
            run = subprocess.run(["bash", str(BUILD), "arm64-v8a"], env=env, capture_output=True, text=True)
            if others > 9:
                self.assertNotEqual(run.returncode, 0)
                return
            self.assertEqual(run.returncode, 0, run.stderr)
            library = Path(scratch) / "out/jniLibs/arm64-v8a/libcac_mobile.so"
            self.assertEqual(library.read_text(), f"library of {BUILD.parent.parent}\n")

    def test_a_library_of_another_worktree_is_never_delivered(self):
        # La caja comparte `target/`: dos veces gana otra rama, y luego ésta.
        self.build("target", others=2)
        self.build("target", others=99)

    def test_the_compiler_is_found_from_anywhere_without_a_target_dir(self):
        # Así corre en GitHub.
        self.build(None)

    def test_the_compiler_is_found_with_an_absolute_target_dir(self):
        # Así corre en la caja.
        self.build("shared-target")


if __name__ == "__main__":
    unittest.main()
