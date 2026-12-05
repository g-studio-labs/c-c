"""round_gate.py: an orchestrator round is skipped only when nothing it reads changed since a round that launched nothing.
gh, systemctl and cac are stubs; the files are real, in a temporary root."""
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from types import SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import round_gate as g  # noqa: E402

NOW = 1_800_000_000


class Reply:
    def __init__(self, body):
        self.body = body

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def read(self):
        return json.dumps(self.body).encode()


class Gate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        self.shared, self.hooks, self.state = t + "/shared", t + "/opt/hooks", t + "/state"
        for d in (self.shared + "/inbox", self.hooks):
            os.makedirs(d)
        self.write(self.shared + "/inbox/acme-ann.jsonl", "a\n")
        self.write(self.shared + "/inbox/attention.jsonl", "b\n")
        self.write(self.hooks + "/guard.py", "guard")
        self.prs = [{"number": 8, "updatedAt": "2026-12-05T10:00:00Z", "isDraft": False, "reviewDecision": "", "headRefOid": "aa"}]
        self.units = ""
        self.tasks = {"inProgress": [{"ref": "proj-1", "updatedAt": "t1", "status": "in_progress"}], "ready": [{"ref": "proj-2", "updatedAt": "t2", "status": "open"}]}
        self.gh_fails = False
        self.env = {"SESSION_ROOT": t, "SESSION_SHARED": self.shared, "SESSION_ROUND_OWNER": "acme-ann", "SESSION_ROUND_STATE": self.state,
                    "SESSION_ROUND_REPOS": "org/repo", "CAC_URL": "https://cac.invalid", "CAC_TOKEN": "tok"}
        self.out = io.StringIO()

    def write(self, path, text, mtime=None):
        with open(path, "w") as f:
            f.write(text)
        os.utime(path, (mtime or NOW, mtime or NOW))

    def fake_run(self, cmd, **kw):
        if cmd[0] == "gh":
            if self.gh_fails:
                return SimpleNamespace(returncode=1, stdout="", stderr="rate limited")
            return SimpleNamespace(returncode=0, stdout=json.dumps(self.prs), stderr="")
        return SimpleNamespace(returncode=0, stdout=self.units, stderr="")

    def opener(self, req, timeout=0):
        return Reply(self.tasks)

    def check(self, now=NOW):
        self.out = io.StringIO()
        return g.check(self.env, self.fake_run, self.opener, now=lambda: now, out=self.out)

    def record(self, rc=0):
        return g.record(rc, self.env, self.fake_run, self.opener)

    def full_round(self, now=NOW, rc=0):
        self.assertEqual(self.check(now), 0)
        self.record(rc)

    def test_the_same_inputs_after_a_round_that_launched_nothing_skip_with_one_line(self):
        self.full_round()
        self.assertEqual(self.check(NOW + 600), g.SKIP)
        line = self.out.getvalue()
        self.assertEqual(len(line.splitlines()), 1)
        self.assertIn("round skipped: nothing changed", line)

    def test_a_first_round_runs(self):
        self.assertEqual(self.check(), 0)
        self.assertIn("no previous round", self.out.getvalue())

    def test_any_single_input_change_runs_the_round(self):
        def inbox_grows():
            self.write(self.shared + "/inbox/acme-ann.jsonl", "a\nmore\n", NOW)

        def attention_touched():
            self.write(self.shared + "/inbox/attention.jsonl", "b\n", NOW + 5)

        def guard_redeployed():
            self.write(self.hooks + "/guard.py", "guard", NOW + 5)

        def a_hook_appears():
            self.write(self.hooks + "/route.py", "r")

        def pr_updated():
            self.prs[0]["updatedAt"] = "2026-12-05T11:00:00Z"

        def pr_reviewed():
            self.prs[0]["reviewDecision"] = "APPROVED"

        def pr_opened():
            self.prs.append({"number": 9, "updatedAt": "x", "isDraft": True, "reviewDecision": "", "headRefOid": "bb"})

        def builder_runs():
            self.units = os.path.basename(self.tmp.name) + "-builder-642.service loaded active running Builder\n"

        def task_touched():
            self.tasks["inProgress"][0]["updatedAt"] = "t9"

        def task_ready():
            self.tasks["ready"].append({"ref": "proj-3", "updatedAt": "t3", "status": "open"})

        for change in (inbox_grows, attention_touched, guard_redeployed, a_hook_appears, pr_updated, pr_reviewed, pr_opened,
                       builder_runs, task_touched, task_ready):
            with self.subTest(change.__name__):
                self.setUp()
                self.full_round()
                change()
                self.assertEqual(self.check(NOW + 600), 0)
                self.assertIn("changed since the previous round", self.out.getvalue())

    def test_a_gh_failure_runs_the_round(self):
        self.full_round()
        self.gh_fails = True
        self.assertEqual(self.check(NOW + 600), 0)
        self.assertIn("cannot read the inputs", self.out.getvalue())

    def test_a_cac_failure_runs_the_round(self):
        self.full_round()
        self.opener = lambda req, timeout=0: (_ for _ in ()).throw(OSError("down"))
        self.assertEqual(self.check(NOW + 600), 0)

    def test_the_six_hour_ceiling_runs_the_round(self):
        self.full_round()
        self.assertEqual(self.check(NOW + 6 * 3600 - 1), g.SKIP)
        self.assertEqual(self.check(NOW + 6 * 3600), 0)
        self.assertIn("ceiling", self.out.getvalue())

    def test_a_skipped_round_does_not_move_the_ceiling(self):
        self.full_round()
        self.assertEqual(self.check(NOW + 5 * 3600), g.SKIP)
        self.assertEqual(self.check(NOW + 6 * 3600 + 60), 0)

    def test_a_failed_previous_round_runs_the_round(self):
        self.full_round(rc=1)
        self.assertEqual(self.check(NOW + 600), 0)
        self.assertIn("failed", self.out.getvalue())

    def test_a_previous_round_that_launched_something_runs_the_round(self):
        self.assertEqual(self.check(), 0)
        os.makedirs(self.state, exist_ok=True)
        with open(self.state + "/launches.log", "w") as f:
            f.write("%d builder 642\n" % (NOW + 30))
        self.record()
        self.assertEqual(self.check(NOW + 600), 0)
        self.assertIn("launched 1", self.out.getvalue())

    def test_launches_from_before_the_round_do_not_count(self):
        os.makedirs(self.state)
        with open(self.state + "/launches.log", "w") as f:
            f.write("%d builder 1\n" % (NOW - 5000))
        self.full_round()
        self.assertEqual(self.check(NOW + 600), g.SKIP)

    def test_the_round_s_own_handoff_writes_do_not_defeat_the_skip(self):
        self.assertEqual(self.check(), 0)
        self.tasks["inProgress"][0]["updatedAt"] = "after-own-handoff"
        self.record()
        self.assertEqual(self.check(NOW + 600), g.SKIP)

    def test_a_change_made_during_the_round_is_not_absorbed(self):
        self.assertEqual(self.check(), 0)
        self.write(self.shared + "/inbox/acme-ann.jsonl", "a\nnew event\n")
        self.record()
        self.assertEqual(self.check(NOW + 600), 0)

    def test_state_lives_in_the_configured_dir_not_tmp(self):
        self.full_round()
        self.assertTrue(os.path.exists(self.state + "/state.json"))
        self.assertFalse(g.state_dir({}).startswith("/tmp"))
        self.assertIn(os.path.expanduser("~"), g.state_dir({}))


class RoundScript(unittest.TestCase):
    """The real `round` and `spawn` scripts with a stub claude, gh and systemctl."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        self.root = t + "/acme"
        for d in ("opt/bin", "opt/hooks", "shared/inbox", "shared/prompts", "stubs", "home", "work"):
            os.makedirs(os.path.join(self.root if d.startswith(("opt", "shared")) else t, d))
        shutil.copy(HERE + "/round", self.root + "/opt/bin/acme-round")
        shutil.copy(HERE + "/spawn", self.root + "/opt/bin/acme-spawn")
        shutil.copy(HERE + "/round_gate.py", self.root + "/opt/hooks/round_gate.py")
        self.calls = t + "/claude-calls"
        self.stub(self.root + "/opt/bin/acme-claude", 'echo "$*" >> "$CALLS"\nexit ${CLAUDE_RC:-0}')
        self.stub(t + "/stubs/gh", "echo '[]'")
        self.stub(t + "/stubs/systemctl", "exit 1" if False else "[ \"$2\" = is-active ] && exit 3; exit 0")
        self.stub(t + "/stubs/systemd-run", "exit 0")
        with open(self.root + "/shared/prompts/round.md", "w") as f:
            f.write("go")
        with open(t + "/work/brief.md", "w") as f:
            f.write("brief")

    def stub(self, path, body):
        with open(path, "w") as f:
            f.write("#!/bin/sh\n" + body + "\n")
        os.chmod(path, 0o755)

    def env(self, **extra):
        t = self.tmp.name
        e = {"HOME": t + "/home", "PATH": t + "/stubs:/usr/bin:/bin", "CALLS": self.calls, "SESSION_ROUND_OWNER": "acme-ann",
             "SESSION_ROUND_REPOS": "", "SESSION_SHARED": self.root + "/shared"}
        e.update(extra)
        return e

    def round(self, **extra):
        return subprocess.run(["/bin/bash", self.root + "/opt/bin/acme-round"], capture_output=True, text=True, env=self.env(**extra))

    def claude_runs(self):
        if not os.path.exists(self.calls):
            return 0
        with open(self.calls) as f:
            return len(f.read().splitlines())

    def test_a_second_round_with_nothing_new_does_not_invoke_claude(self):
        self.assertEqual(self.round().returncode, 0)
        res = self.round()
        self.assertEqual((res.returncode, self.claude_runs()), (0, 1), res.stderr)
        self.assertIn("round skipped", res.stdout)

    def test_a_spawn_during_a_round_makes_the_next_round_run(self):
        self.stub(self.root + "/opt/bin/acme-claude", 'echo "$*" >> "$CALLS"\n/bin/bash "%s" builder 642 "%s/work/brief.md"' % (self.root + "/opt/bin/acme-spawn", self.tmp.name))
        self.assertEqual(self.round().returncode, 0)
        self.assertEqual(self.round().returncode, 0)
        self.assertEqual(self.claude_runs(), 2)

    def test_a_failed_round_keeps_its_exit_code_and_the_next_one_runs(self):
        self.assertEqual(self.round(CLAUDE_RC="7").returncode, 7)
        self.assertEqual(self.round().returncode, 0)
        self.assertEqual(self.claude_runs(), 2)

    def test_a_broken_gate_lets_the_round_run(self):
        with open(self.root + "/opt/hooks/round_gate.py", "w") as f:
            f.write("raise SystemExit(1)\n")
        self.assertEqual(self.round().returncode, 0)
        self.assertEqual(self.claude_runs(), 1)


if __name__ == "__main__":
    unittest.main()
