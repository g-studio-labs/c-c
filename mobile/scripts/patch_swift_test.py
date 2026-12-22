"""Run with: python3 -I mobile/scripts/patch_swift_test.py"""

import pathlib
import subprocess
import sys
import tempfile
import unittest

PATCH = pathlib.Path(__file__).resolve().parent / "patch_swift.py"

# Lo que UniFFI 0.29 escribe para un motor asíncrono puesto por la plataforma.
GENERATED = """    let task = Task {
    }
    let task = Task {
    }
extension Task: UniffiForeignFutureTask {}
        // cancellation flag or call `Task.checkCancellation()`.
"""


def patch(text):
    with tempfile.TemporaryDirectory() as folder:
        path = pathlib.Path(folder, "cac_mobile.swift")
        path.write_text(text, encoding="utf-8")
        run = subprocess.run([sys.executable, "-I", str(PATCH), str(path)], capture_output=True, text=True)
        return run.returncode, path.read_text(encoding="utf-8")


class PatchSwiftTest(unittest.TestCase):
    def test_every_swift_task_is_named_with_its_module(self):
        code, out = patch(GENERATED)
        self.assertEqual(code, 0)
        self.assertEqual(out.count("let task = _Concurrency.Task {"), 2)
        self.assertIn("extension _Concurrency.Task: UniffiForeignFutureTask {}", out)

    def test_a_shape_uniffi_did_not_use_before_stops_the_build(self):
        for changed in (GENERATED.replace("extension Task:", "extension Task<Void, Never>:"),
                        GENERATED + "    var other: Task<Void, Never>\n",
                        "nothing to patch\n"):
            code, out = patch(changed)
            self.assertNotEqual(code, 0, changed)
            self.assertEqual(out, changed)


if __name__ == "__main__":
    unittest.main()
