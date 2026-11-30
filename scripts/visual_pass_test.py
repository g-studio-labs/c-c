"""Tests for the visual pass: python3 -I scripts/visual_pass_test.py"""

import os
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "visual-pass.sh")
CHECK = os.path.join(HERE, "visual_pass_check.py")
sys.path.insert(0, HERE)
import visual_pass_check  # noqa: E402


def png(width, height, pixel, color=2, mode=0, lit_rows=0):
    """A PNG of `pixel`, with `lit_rows` white rows at the top. `mode` is the
    PNG row filter used for every row (0 none, 1 sub, 2 up)."""
    step = 3 if color == 2 else 4
    white = bytes([255] * step)
    rows = []
    for y in range(height):
        row = white * width if y < lit_rows else (bytes(pixel) + bytes([255] * (step - 3))) * width
        rows.append(row)
    raw = b""
    for y, row in enumerate(rows):
        line = bytearray(row)
        if mode == 1:
            for x in range(len(line) - 1, step - 1, -1):
                line[x] = (line[x] - line[x - step]) & 255
        elif mode == 2 and y:
            line = bytearray((a - b) & 255 for a, b in zip(row, rows[y - 1]))
        raw += bytes([mode]) + bytes(line)

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    header = struct.pack(">IIBBBBB", width, height, 8, color, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def run(*args, env=None):
    return subprocess.run(args, capture_output=True, text=True, env={**os.environ, **(env or {})})


class BlackFrame(unittest.TestCase):
    def check(self, data):
        with tempfile.NamedTemporaryFile(suffix=".png") as handle:
            handle.write(data)
            handle.flush()
            return run(sys.executable, "-I", CHECK, handle.name)

    def test_a_black_capture_fails(self):
        for color in (2, 6):
            result = self.check(png(40, 30, (0, 0, 0), color))
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("black", result.stderr)

    def test_a_drawn_capture_passes_under_every_row_filter(self):
        for mode in (0, 1, 2):
            result = self.check(png(40, 30, (0, 0, 0), mode=mode, lit_rows=10))
            self.assertEqual(result.returncode, 0, f"filter {mode}: {result.stderr}")
            share = visual_pass_check.lit_share(png(10, 10, (0, 0, 0), mode=mode, lit_rows=5))
            self.assertAlmostEqual(share, 0.5, msg=f"filter {mode}")

    def test_a_dark_theme_is_not_a_black_frame(self):
        self.assertEqual(self.check(png(40, 30, (24, 26, 32))).returncode, 0)

    def test_a_file_that_is_not_a_picture_is_not_a_pass(self):
        self.assertEqual(self.check(b"not a png").returncode, 2)

    def test_the_lit_share_is_measured_not_guessed(self):
        share = visual_pass_check.lit_share(png(10, 10, (0, 0, 0), lit_rows=3))
        self.assertAlmostEqual(share, 0.3)


class Screens(unittest.TestCase):
    def test_a_screen_that_does_not_exist_fails_before_anything_starts(self):
        with tempfile.TemporaryDirectory() as out:
            result = run(SCRIPT, "requests", "no-such-screen", env={"CAC_OUT": out})
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn("no-such-screen", result.stderr)
            self.assertEqual(os.listdir(out), [], "nothing was captured before refusing")

    def test_it_refuses_to_run_outside_the_box(self):
        result = run(SCRIPT, "requests", env={"CAC_OUT": "/nonexistent"})
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("build box", result.stderr)

    def test_it_asks_for_a_screen(self):
        self.assertEqual(run(SCRIPT, env={"CAC_OUT": "/nonexistent"}).returncode, 2)

    def test_the_screens_the_task_names_exist(self):
        listed = run(SCRIPT, "--list").stdout.split()
        for screen in ("requests", "organization", "my-work", "task"):
            self.assertIn(screen, listed)

    def test_every_screen_launches_with_a_link_the_app_opens(self):
        links = open(SCRIPT).read()
        for route in ("cac://requests", "cac://organization", "cac://tasks?task="):
            self.assertIn(route, links)


if __name__ == "__main__":
    unittest.main()
