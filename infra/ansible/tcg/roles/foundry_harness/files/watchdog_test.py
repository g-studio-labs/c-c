import io
import os
import sys
import unittest
import unittest.mock
from types import SimpleNamespace

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import watchdog as w  # noqa: E402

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

    def run_main(self, out, code, task="proj-1", units=(), timer_result=(0, "")):
        calls, notes = [], []
        cmd_line = "claude -p go"

        def run(cmd, **kw):
            calls.append(cmd)
            if cmd[:3] == ["systemctl", "--user", "list-units"]:
                return SimpleNamespace(returncode=0, stdout="".join("%s loaded active waiting\n" % u for u, _ in units), stderr="")
            if cmd[:3] == ["systemctl", "--user", "show"]:
                exec_line = dict((u.replace(".timer", ".service"), c) for u, c in units)[cmd[3]]
                return SimpleNamespace(returncode=0, stdout="{ path=/usr/bin/claude ; argv[]=%s ; ignore_errors=no }\n" % exec_line, stderr="")
            if cmd[0] == "systemd-run":
                return SimpleNamespace(returncode=timer_result[0], stdout="", stderr=timer_result[1])
            return SimpleNamespace(returncode=code, stdout=out, stderr="")

        os.environ["SESSION_TASK"] = task
        self.addCleanup(os.environ.pop, "SESSION_TASK", None)
        rc = w.main(["w", "--", "claude", "-p", "go"], run=run, now=lambda: NOW, handoff=lambda t, text: notes.append((t, text)))
        return rc, calls, notes

    def test_a_usage_limit_stop_writes_the_handoff_and_schedules_the_resume_after_the_reset(self):
        rc, calls, notes = self.run_main("Claude AI usage limit reached|1800003600", 1)
        self.assertEqual(rc, 0)
        self.assertEqual(notes[0][0], "proj-1")
        self.assertIn("resumes by itself", notes[0][1])
        timer = calls[-1]
        self.assertEqual(timer[:3], ["systemd-run", "--user", "--unit"])
        self.assertEqual(timer[timer.index("--on-calendar") + 1], "2027-01-15 09:02:00 UTC")
        self.assertEqual(timer[timer.index("--") + 1:], ["claude", "-p", "go"])

    def test_a_clean_run_and_an_ordinary_failure_schedule_nothing(self):
        for out, code in (("done", 0), ("error: boom", 3)):
            rc, calls, notes = self.run_main(out, code)
            self.assertEqual((rc, notes), (code, []))
            self.assertFalse([c for c in calls if c[0] == "systemd-run"])

    def test_scheduling_a_resume_that_already_exists_is_not_a_failure_and_keeps_the_handoff_untouched(self):
        msg = "Failed to start transient timer unit: Unit resume-1800003720.timer was already loaded or has a fragment file."
        rc, calls, notes = self.run_main("Claude AI usage limit reached|1800003600", 1, timer_result=(1, msg))
        self.assertEqual((rc, notes), (0, []))

    def test_any_other_systemd_run_failure_is_reported(self):
        rc, calls, notes = self.run_main("Claude AI usage limit reached|1800003600", 1, timer_result=(1, "Failed to connect to bus"))
        self.assertEqual(rc, 1)
        self.assertEqual(notes, [])

    def test_a_pending_resume_for_the_same_command_skips_the_run_and_says_until_when(self):
        units = [("resume-1800003720.timer", "claude -p go")]
        with unittest.mock.patch("sys.stdout", new_callable=io.StringIO) as out:
            rc, calls, notes = self.run_main("must not run", 1, units=units)
        self.assertEqual((rc, notes), (0, []))
        self.assertNotIn(["claude", "-p", "go"], calls)
        self.assertIn("2027-01-15 09:02:00 UTC", out.getvalue())

    def test_a_pending_resume_for_another_command_or_already_due_does_not_block_the_run(self):
        other = [("resume-1800003720.timer", "claude -p other")]
        self.assertIn(["claude", "-p", "go"], self.run_main("done", 0, units=other)[1])
        due = [("resume-1799999000.timer", "claude -p go")]
        self.assertIn(["claude", "-p", "go"], self.run_main("done", 0, units=due)[1])

    def test_the_reset_clock_honours_the_zone_in_parentheses(self):
        self.assertEqual(w.reset_epoch("You've hit your 5-hour limit · resets 10am (UTC)", NOW) - NOW, 2 * 3600)
        # 4am Mexico City (UTC-6, no DST in 2027) is 10:00 UTC
        self.assertEqual(w.reset_epoch("usage limit reached, resets 4am (America/Mexico_City)", NOW) - NOW, 2 * 3600)
        # 9am in Madrid (UTC+1 in January) is 08:00 UTC, already past, so tomorrow
        self.assertEqual(w.reset_epoch("usage limit reached, resets 9am (Europe/Madrid)", NOW) - NOW, 24 * 3600)

    def test_an_unknown_zone_is_retried_in_an_hour_instead_of_read_as_utc(self):
        self.assertEqual(w.reset_epoch("usage limit reached, resets 4am (Mars/Olympus)", NOW) - NOW, 3600)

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
