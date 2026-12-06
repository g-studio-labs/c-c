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


def paeth(a, b, c):
    """Its own copy, from the PNG spec: the encoder must not share the decoder's mistakes."""
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def filtered(rows, mode, step):
    """The rows as a PNG stream, every one with filter `mode` (0 none, 1 sub, 2 up, 3 average, 4 Paeth)."""
    raw, prev = b"", bytes(len(rows[0]))
    for row in rows:
        line = bytearray()
        for x, value in enumerate(row):
            left = row[x - step] if x >= step else 0
            up = prev[x]
            corner = prev[x - step] if x >= step else 0
            guess = (0, left, up, (left + up) // 2, paeth(left, up, corner))[mode]
            line.append((value - guess) & 255)
        raw += bytes([mode]) + bytes(line)
        prev = row
    return raw


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def png_of(pixels, color=2, mode=0, idats=1):
    """A PNG of `pixels` (rows of (r, g, b)), the compressed stream cut into `idats` IDAT chunks."""
    step = 3 if color == 2 else 4
    rows = [bytes(v for pixel in row for v in (tuple(pixel) + (255,) * (step - 3))) for row in pixels]
    packed = zlib.compress(filtered(rows, mode, step))
    cut = max(1, len(packed) // idats)
    parts = [packed[i : i + cut] for i in range(0, len(packed), cut)]
    header = struct.pack(">IIBBBBB", len(pixels[0]), len(pixels), 8, color, 0, 0, 0)
    body = b"".join(chunk(b"IDAT", part) for part in parts)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + body + chunk(b"IEND", b"")


def png(width, height, pixel, color=2, mode=0, lit_rows=0):
    """A PNG of `pixel`, with `lit_rows` white rows at the top."""
    rows = [[(255, 255, 255) if y < lit_rows else pixel] * width for y in range(height)]
    return png_of(rows, color, mode)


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


def scattered(width, height, lit, off=(0, 0, 0), on=(200, 200, 200)):
    """Rows where the lit pixels follow no row or column pattern, and how many there are."""
    rows = [[on if (x * 7 + y * 13 + x * y) % 10 < lit else off for x in range(width)] for y in range(height)]
    return rows, sum(row.count(on) for row in rows) / (width * height)


class Decoding(unittest.TestCase):
    """The decoder reads what the encoder wrote, for every filter and every shape of stream."""

    def test_every_filter_gives_back_the_picture(self):
        rows, expected = scattered(37, 29, 3)
        for color in (2, 6):
            for mode in (0, 1, 2, 3, 4):
                share = visual_pass_check.lit_share(png_of(rows, color, mode))
                self.assertAlmostEqual(share, expected, msg=f"color {color}, filter {mode}")

    def test_every_filter_gives_back_every_value(self):
        # Many levels, so the corner pixel is sometimes the closest one (what the Paeth filter picks it for).
        pixels = [[((x * 53 + y * 97) % 256, (x * y * 31 + 7) % 256, (x * 11 + y * 5) % 256) for x in range(33)] for y in range(25)]
        for color in (2, 6):
            for mode in (0, 1, 2, 3, 4):
                rows, step = visual_pass_check.read_pixels(png_of(pixels, color, mode))
                got = [[tuple(row[x : x + 3]) for x in range(0, len(row), step)] for row in rows]
                self.assertEqual(got, pixels, f"color {color}, filter {mode}")

    def test_a_stream_cut_in_several_idat_chunks_is_read_whole(self):
        rows, expected = scattered(60, 40, 4)
        for mode in (0, 4):
            share = visual_pass_check.lit_share(png_of(rows, 2, mode, idats=5))
            self.assertAlmostEqual(share, expected, msg=f"filter {mode}")

    def test_colour_in_a_single_channel_is_not_black(self):
        for on in ((255, 0, 0), (0, 255, 0), (0, 0, 255)):
            rows, expected = scattered(30, 30, 5, on=on)
            self.assertAlmostEqual(visual_pass_check.lit_share(png_of(rows)), expected, msg=str(on))

    def test_the_black_line_is_a_level_not_a_guess(self):
        edge = visual_pass_check.BLACK
        self.assertEqual(visual_pass_check.lit_share(png(10, 10, (edge, edge, edge))), 0.0)
        self.assertEqual(visual_pass_check.lit_share(png(10, 10, (0, 0, edge + 1))), 1.0)


class Pointer(unittest.TestCase):
    def test_only_the_pointer_lit_is_still_a_black_frame(self):
        # 50 lit pixels in 10 000: the cursor on an empty frame.
        rows = [[(0, 0, 0)] * 100 for _ in range(100)]
        for x in range(10):
            for y in range(5):
                rows[y][x] = (255, 255, 255)
        with tempfile.NamedTemporaryFile(suffix=".png") as handle:
            handle.write(png_of(rows, 2, 4))
            handle.flush()
            result = run(sys.executable, "-I", CHECK, handle.name)
        self.assertEqual(result.returncode, 1, result.stderr)


class Twins(unittest.TestCase):
    def pair(self, one, other):
        with tempfile.TemporaryDirectory() as folder:
            paths = []
            for name, data in (("a.png", one), ("b.png", other)):
                paths.append(os.path.join(folder, name))
                with open(paths[-1], "wb") as handle:
                    handle.write(data)
            return run(sys.executable, "-I", CHECK, "--distinct", *paths)

    def test_two_screens_with_the_same_picture_fail(self):
        same = png(20, 20, (30, 30, 40), lit_rows=5)
        result = self.pair(same, same)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("same picture", result.stderr)

    def test_two_different_screens_pass(self):
        self.assertEqual(self.pair(png(20, 20, (30, 30, 40), lit_rows=5), png(20, 20, (30, 30, 40), lit_rows=6)).returncode, 0)


class Screens(unittest.TestCase):
    def test_a_screen_that_does_not_exist_fails_before_anything_starts(self):
        with tempfile.TemporaryDirectory() as out:
            result = run(SCRIPT, "requests", "no-such-screen", env={"CAC_OUT": out})
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn("no-such-screen", result.stderr)
            self.assertEqual(os.listdir(out), [], "nothing was captured before refusing")

    def fake_cargo(self, folder):
        """A `cargo` first in the PATH that only writes down that it was called."""
        bin_dir = os.path.join(folder, "bin")
        os.mkdir(bin_dir)
        called = os.path.join(folder, "cargo-called")
        with open(os.path.join(bin_dir, "cargo"), "w") as handle:
            handle.write(f'#!/bin/sh\necho "$@" >> {called}\nexit 1\n')
        os.chmod(os.path.join(bin_dir, "cargo"), 0o755)
        return {"PATH": bin_dir + os.pathsep + os.environ["PATH"], "CAC_OUT": os.path.join(folder, "out")}, called

    def test_without_the_boxs_word_nothing_is_built(self):
        with tempfile.TemporaryDirectory() as folder:
            env, called = self.fake_cargo(folder)
            env["CAC_BOX"] = ""
            result = run(SCRIPT, "requests", env=env)
            self.assertFalse(os.path.exists(called), "cargo was called outside the box")
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn("build box", result.stderr)

    def test_with_the_boxs_word_it_goes_on_to_build(self):
        with tempfile.TemporaryDirectory() as folder:
            env, called = self.fake_cargo(folder)
            env["CAC_BOX"] = "1"
            run(SCRIPT, "requests", env=env)
            self.assertTrue(os.path.exists(called), "with CAC_BOX=1 it never reached cargo")

    def test_remote_sh_is_what_says_it_is_the_box(self):
        with open(os.path.join(HERE, "remote.sh"), encoding="utf-8") as handle:
            self.assertIn("export CAC_BOX=1", handle.read())

    def test_it_asks_for_a_screen(self):
        self.assertEqual(run(SCRIPT, env={"CAC_OUT": "/nonexistent"}).returncode, 2)

    def test_the_screens_the_task_names_exist(self):
        listed = run(SCRIPT, "--list").stdout.split()
        for screen in ("requests", "organization", "my-work", "task", "goals", "doc"):
            self.assertIn(screen, listed)

    def test_the_task_screen_opens_a_task_the_server_serves_by_its_id(self):
        import re
        links = open(SCRIPT).read()
        server = open(os.path.join(HERE, "..", "desktop", "examples", "visual_server.rs")).read()
        written = re.search(r'\[task\]="cac://tasks\?task=([^"]+)"', links).group(1)
        # The app only asks by id for a uuid; anything else it asks tasks/by-ref/…, which the fake does not serve.
        self.assertRegex(written, r"^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
        self.assertIn(f'const TASK_ID: &str = "{written}";', server)

    def test_the_goals_screen_opens_a_goal_the_server_serves_by_its_id(self):
        import re
        links = open(SCRIPT).read()
        server = open(os.path.join(HERE, "..", "desktop", "examples", "visual_server.rs")).read()
        written = re.search(r'\[goals\]="cac://goals\?goal=([^"]+)"', links).group(1)
        self.assertIn(f'const GOAL_ID: &str = "{written}";', server)
        # The task's chip names the same goal, so the «task» capture shows it too.
        self.assertIn('detail["task"]["goalId"] = json!(GOAL_ID);', server)

    def test_what_the_fake_does_not_serve_is_said_and_every_pass_compares_its_pictures(self):
        script = open(SCRIPT).read()
        server = open(os.path.join(HERE, "..", "desktop", "examples", "visual_server.rs")).read()
        self.assertIn('println!("unmatched', server)
        self.assertIn("grep '^unmatched '", script)
        self.assertIn("--distinct", script)

    def test_the_capture_leaves_the_pointer_out_and_fits_the_window(self):
        script = open(SCRIPT).read()
        self.assertIn("maim -u", script)
        self.assertIn('maim -u ${wid:+-i "$wid"}', script)
        self.assertIn("getwindowgeometry", script)

    def test_the_doc_screen_is_seen_by_a_superadmin_and_served(self):
        # Without it the review's verdicts are not drawn, and the capture
        # cannot show them (command-and-control-616).
        script = open(SCRIPT).read()
        server = open(os.path.join(HERE, "..", "desktop", "examples", "visual_server.rs")).read()
        self.assertIn("[doc]=1", script)
        self.assertIn('"superadmin":true', script)
        self.assertIn('get("/api/v1/docs/space/a")', server)

    def test_every_screen_launches_with_a_link_the_app_opens(self):
        links = open(SCRIPT).read()
        for route in ("cac://requests", "cac://organization", "cac://tasks?task=", "cac://goals?goal="):
            self.assertIn(route, links)


class Displays(unittest.TestCase):
    """A dead Xvfb's lock must not use up a display; a live one's must be respected."""

    def pick(self, locks):
        with tempfile.TemporaryDirectory() as d:
            for n, pid in locks.items():
                with open(os.path.join(d, f".X{n}-lock"), "w") as f:
                    f.write(f"{pid:>10}\n")
            out = subprocess.run(
                ["bash", "-c", '. "$1"; free_display', "_", os.path.join(HERE, "xdisplay.sh")],
                env={**os.environ, "X_LOCK_DIR": d}, capture_output=True, text=True,
            )
            return out.returncode, out.stdout.strip(), sorted(os.listdir(d))

    def dead_pid(self):
        p = subprocess.Popen(["true"])
        p.wait()
        return p.pid

    def test_stale_lock_is_cleared(self):
        code, shown, left = self.pick({99: self.dead_pid()})
        self.assertEqual((code, shown, left), (0, ":99", []))

    def test_live_lock_is_skipped(self):
        code, shown, left = self.pick({99: os.getpid()})
        self.assertEqual((code, shown, left), (0, ":98", [".X99-lock"]))

    def test_all_five_held(self):
        code, _, _ = self.pick({n: os.getpid() for n in (99, 98, 97, 96, 95)})
        self.assertNotEqual(code, 0)


if __name__ == "__main__":
    unittest.main()
