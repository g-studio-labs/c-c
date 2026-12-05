import json
import os
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import unit_failed as u  # noqa: E402


class UnitFailed(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.calls = []

    def run_for(self, unit, restart, result="start-limit-hit", now=1000.0):
        def systemctl(*args):
            self.calls.append(args)
            return {"Restart": restart, "Result": result} if args[0] == "show" else ""
        return u.main(["unit_failed.py", unit], outbox=self.tmp.name, user="acme-ann", run=systemctl, now=now)

    def rows(self):
        out = []
        for name in sorted(n for n in os.listdir(self.tmp.name) if n.endswith(".json")):
            with open(os.path.join(self.tmp.name, name)) as f:
                out.append(json.load(f))
        return out

    def test_a_stopped_unit_leaves_one_notice_in_the_outbox(self):
        self.assertEqual(self.run_for("acme-router.service", "always"), 0)
        rows = self.rows()
        self.assertEqual(len(rows), 1)
        self.assertEqual({k: rows[0][k] for k in ("kind", "unit", "user", "retry")},
                         {"kind": "unit-failed", "unit": "acme-router.service", "user": "acme-ann", "retry": True})
        self.assertTrue(rows[0]["stopped"])

    def test_a_crash_that_systemd_restarts_by_itself_leaves_nothing(self):
        for result in ("exit-code", "signal", "success", ""):
            self.assertEqual(self.run_for("acme-router.service", "always", result), 0)
        self.assertEqual(self.rows(), [])
        self.assertEqual([c for c in self.calls if c[0] == "run"], [])
        self.run_for("acme-router.service", "always", "start-limit-hit")
        self.assertEqual(len(self.rows()), 1)

    def test_a_unit_that_keeps_stopping_is_told_once_an_hour_and_retried_every_time(self):
        self.run_for("acme-router.service", "always", now=1000.0)
        self.run_for("acme-router.service", "always", now=1000.0 + 1800)
        self.assertEqual(len(self.rows()), 1)
        self.assertEqual(len([c for c in self.calls if c[0] == "run"]), 2)
        self.run_for("acme-cac-listen.service", "always", now=1000.0 + 1800)
        self.assertEqual(len(self.rows()), 2)
        self.run_for("acme-router.service", "always", now=1000.0 + 3600)
        self.assertEqual(len(self.rows()), 3)

    def test_the_quiet_hour_of_one_user_does_not_silence_the_same_unit_of_another(self):
        def systemctl(*args):
            return {"Restart": "no", "Result": "exit-code"}
        for user in ("acme-ann", "acme-bob", "acme-ann"):
            self.assertEqual(u.main(["unit_failed.py", "acme-round.service"], outbox=self.tmp.name, user=user, run=systemctl, now=1000.0), 0)
        self.assertEqual(sorted(r["user"] for r in self.rows()), ["acme-ann", "acme-bob"])

    def test_a_stamp_that_cannot_be_read_or_written_never_costs_the_notice(self):
        os.mkdir(os.path.join(self.tmp.name, ".unit-failed-acme-ann-acme-router.service"))
        self.assertEqual(self.run_for("acme-router.service", "always"), 0)
        self.assertEqual(self.run_for("acme-router.service", "always", now=1000.0 + 60), 0)
        self.assertEqual(len(self.rows()), 2)
        with open(os.path.join(self.tmp.name, ".unit-failed-acme-ann-acme-cac-listen.service"), "w") as f:
            f.write("not a time")
        self.assertEqual(self.run_for("acme-cac-listen.service", "always"), 0)
        self.assertEqual(len(self.rows()), 3)

    def test_a_failed_round_is_told_as_one_failed_run_without_a_retry(self):
        self.run_for("acme-round.service", "no", "exit-code")
        self.run_for("acme-round.service", "no", "exit-code", now=1000.0 + 600)
        rows = self.rows()
        self.assertEqual(len(rows), 1)
        self.assertEqual((rows[0]["stopped"], rows[0]["retry"]), (False, False))
        self.assertEqual([c for c in self.calls if c[0] == "run"], [])

    def test_a_restarting_unit_is_tried_again_later_and_a_oneshot_is_not(self):
        self.run_for("acme-router.service", "always")
        retry = [c for c in self.calls if c[0] == "run"]
        self.assertEqual(len(retry), 1)
        self.assertIn("--on-active=30min", retry[0])
        self.assertIn("--unit=retry-acme-router", retry[0])
        self.assertIn("systemctl --user reset-failed acme-router.service; systemctl --user start acme-router.service", " ".join(retry[0]))
        self.calls.clear()
        self.run_for("acme-round.service", "no")
        self.assertEqual([c for c in self.calls if c[0] == "run"], [])
        self.assertFalse(self.rows()[-1]["retry"])

    def test_a_retry_that_could_not_be_scheduled_is_not_promised(self):
        def systemctl(*args):
            if args[0] == "run":
                raise OSError("no bus")
            return {"Restart": "always", "Result": "start-limit-hit"}
        self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", run=systemctl, now=1000.0), 0)
        self.assertEqual([(r["stopped"], r["retry"]) for r in self.rows()], [(True, False)])

    def test_a_unit_whose_state_cannot_be_read_is_still_told(self):
        def systemctl(*args):
            raise OSError("no bus")
        self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", run=systemctl, now=1000.0), 0)
        self.assertEqual(len(self.rows()), 1)

    def test_a_state_read_that_times_out_is_still_told(self):
        def systemctl(*args):
            raise subprocess.TimeoutExpired("systemctl", 10)
        self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", run=systemctl, now=1000.0), 0)
        self.assertEqual(len(self.rows()), 1)

    def test_the_state_is_read_from_what_systemctl_show_really_prints(self):
        state = {"Restart": "always", "Result": "exit-code", "NRestarts": "2"}
        calls = []

        def fake_run(argv, **kw):
            calls.append(argv)
            out = ""
            if argv[:3] == ["systemctl", "--user", "show"]:
                asked = [argv[i + 1] for i, a in enumerate(argv) if a == "-p"]
                out = "".join((state[k] if "--value" in argv else "%s=%s" % (k, state[k])) + "\n" for k in asked)
            return subprocess.CompletedProcess(argv, 0, stdout=out, stderr="")

        with mock.patch.object(u.subprocess, "run", fake_run):
            self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", now=1000.0), 0)
            self.assertEqual(self.rows(), [])
            self.assertEqual(calls[0][-1], "acme-router.service")
            state["Result"] = "start-limit-hit"
            self.assertEqual(u.main(["unit_failed.py", "acme-router.service"], outbox=self.tmp.name, user="acme-ann", now=1000.0), 0)
        self.assertEqual([(r["stopped"], r["retry"]) for r in self.rows()], [(True, True)])
        self.assertEqual([c[0] for c in calls], ["systemctl", "systemctl", "systemd-run"])

    def test_an_unsafe_unit_name_is_refused(self):
        for bad in ("../x.service", "a b.service", "", "x;rm.service"):
            self.assertNotEqual(self.run_for(bad, "always"), 0, bad)
        self.assertEqual(self.rows(), [])


if __name__ == "__main__":
    unittest.main()
