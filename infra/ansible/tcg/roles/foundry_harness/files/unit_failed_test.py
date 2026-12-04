import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import unit_failed as u  # noqa: E402


class UnitFailed(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.calls = []

    def run_for(self, unit, restart):
        def systemctl(*args):
            self.calls.append(args)
            return restart if args[0] == "show" else ""
        return u.main(["unit_failed.py", unit], outbox=self.tmp.name, user="acme-ann", run=systemctl)

    def rows(self):
        out = []
        for name in sorted(os.listdir(self.tmp.name)):
            with open(os.path.join(self.tmp.name, name)) as f:
                out.append(json.load(f))
        return out

    def test_a_stopped_unit_leaves_one_notice_in_the_outbox(self):
        self.assertEqual(self.run_for("acme-router.service", "always"), 0)
        rows = self.rows()
        self.assertEqual(len(rows), 1)
        self.assertEqual({k: rows[0][k] for k in ("kind", "unit", "user", "retry")},
                         {"kind": "unit-failed", "unit": "acme-router.service", "user": "acme-ann", "retry": True})

    def test_a_restarting_unit_is_tried_again_later_and_a_oneshot_is_not(self):
        self.run_for("acme-router.service", "always")
        retry = [c for c in self.calls if c[0] == "run"]
        self.assertEqual(len(retry), 1)
        self.assertIn("--on-active=30min", retry[0])
        self.assertIn("systemctl --user reset-failed acme-router.service; systemctl --user start acme-router.service", " ".join(retry[0]))
        self.calls.clear()
        self.run_for("acme-round.service", "no")
        self.assertEqual([c for c in self.calls if c[0] == "run"], [])
        self.assertFalse(self.rows()[-1]["retry"])

    def test_the_notice_is_written_before_the_retry_is_scheduled(self):
        def systemctl(*args):
            if args[0] == "run":
                self.assertEqual(len(self.rows()), 1)
                raise OSError("no bus")
            return "always"
        self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", run=systemctl), 0)
        self.assertEqual(len(self.rows()), 1)

    def test_an_unsafe_unit_name_is_refused(self):
        for bad in ("../x.service", "a b.service", "", "x;rm.service"):
            self.assertNotEqual(self.run_for(bad, "always"), 0, bad)
        self.assertEqual(self.rows(), [])


if __name__ == "__main__":
    unittest.main()
