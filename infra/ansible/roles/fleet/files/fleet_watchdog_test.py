import os
import sys
import unittest
from types import SimpleNamespace

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fleet_watchdog as w  # noqa: E402

NOW = 1_800_000_000  # 2027-01-15 08:00:00 UTC


class Watchdog(unittest.TestCase):
    def test_the_reset_time_is_read_from_the_epoch_form(self):
        self.assertEqual(w.reset_epoch("Claude AI usage limit reached|1800003600", NOW), 1800003600)

    def test_the_reset_time_is_read_from_a_clock_form_and_rolls_to_tomorrow(self):
        self.assertEqual(w.reset_epoch("Your limit will reset at 3pm (UTC)", NOW) - NOW, 7 * 3600)
        self.assertEqual(w.reset_epoch("usage limit reached, resets 7am UTC", NOW) - NOW, 23 * 3600)
        self.assertEqual(w.reset_epoch("usage limit reached, resets 12am UTC", NOW) - NOW, 16 * 3600)

    def test_an_ordinary_failure_is_not_a_usage_limit(self):
        self.assertIsNone(w.reset_epoch("error: tests failed (3 failures)", NOW))

    def run_main(self, out, code, task="proj-1"):
        calls, notes = [], []

        def run(cmd, **kw):
            calls.append(cmd)
            return SimpleNamespace(returncode=code if len(calls) == 1 else 0, stdout=out, stderr="")

        os.environ["FLEET_TASK"] = task
        self.addCleanup(os.environ.pop, "FLEET_TASK", None)
        rc = w.main(["w", "--", "claude", "-p", "go"], run=run, now=lambda: NOW, handoff=lambda t, text: notes.append((t, text)))
        return rc, calls, notes

    def test_a_usage_limit_stop_writes_the_handoff_and_schedules_the_resume_after_the_reset(self):
        rc, calls, notes = self.run_main("Claude AI usage limit reached|1800003600", 1)
        self.assertEqual(rc, 0)
        self.assertEqual(notes[0][0], "proj-1")
        self.assertIn("resumes by itself", notes[0][1])
        timer = calls[1]
        self.assertEqual(timer[:3], ["systemd-run", "--user", "--unit"])
        self.assertEqual(timer[timer.index("--on-calendar") + 1], "2027-01-15 09:02:00 UTC")
        self.assertEqual(timer[timer.index("--") + 1:], ["claude", "-p", "go"])

    def test_a_clean_run_and_an_ordinary_failure_schedule_nothing(self):
        self.assertEqual(self.run_main("done", 0)[1:], ([["claude", "-p", "go"]], []))
        rc, calls, notes = self.run_main("error: boom", 3)
        self.assertEqual((rc, len(calls), notes), (3, 1, []))

    def test_the_handoff_is_written_with_the_task_and_token_only(self):
        sent = []

        class Res:
            status = 200
            def __enter__(self): return self
            def __exit__(self, *a): return False

        opener = lambda req, timeout: (sent.append(req), Res())[1]
        self.assertFalse(w.write_handoff("", "x", {"CAC_TOKEN": "t"}, opener))
        self.assertFalse(w.write_handoff("proj-1", "x", {}, opener))
        self.assertEqual(sent, [])
        self.assertTrue(w.write_handoff("proj-1", "x", {"CAC_TOKEN": "t", "CAC_URL": "https://cac.example"}, opener))
        self.assertEqual((sent[0].method, sent[0].full_url), ("PATCH", "https://cac.example/api/v1/tasks/proj-1"))


if __name__ == "__main__":
    unittest.main()
