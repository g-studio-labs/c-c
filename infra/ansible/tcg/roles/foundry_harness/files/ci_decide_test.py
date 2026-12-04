"""ci_decide.py: whether the harness runs for a change, and the gate that the ruleset requires (command-and-control-623).

Both fail closed: a decision that cannot be computed means the tests and the shards run.
"""
import os
import subprocess
import sys
import tempfile
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "ci_decide.py")
ZERO = "0" * 40
GIT = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]


def run(*args, cwd=None, env=None):
    res = subprocess.run([sys.executable, SCRIPT, *args], cwd=cwd, env=env, capture_output=True, text=True)
    return res.returncode, res.stdout.strip()


class Repo:
    def __init__(self, root):
        self.root = root
        self.git("init", "-q", "-b", "main")
        self.write("README.md", "x\n")
        self.base = self.commit("base")

    def git(self, *args):
        return subprocess.run(GIT + list(args), cwd=self.root, check=True, capture_output=True, text=True).stdout.strip()

    def write(self, path, text="y\n"):
        full = os.path.join(self.root, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w") as f:
            f.write(text)

    def commit(self, msg):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg)
        return self.git("rev-parse", "HEAD")


class Changes(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.repo = Repo(self.tmp.name)

    def decide(self, event="pull_request", base=None):
        return run("changes", "--event", event, "--base", self.repo.base if base is None else base, cwd=self.tmp.name)

    def after(self, *paths):
        for p in paths:
            self.repo.write(p)
        self.repo.commit("change")

    def test_a_change_in_the_harness_runs_it(self):
        self.after("infra/ansible/tcg/roles/foundry_harness/files/guard.py")
        self.assertEqual(self.decide(), (0, "harness=true"))

    def test_a_change_anywhere_in_the_workflows_runs_it(self):
        for path in (".github/workflows/ops.yml", ".github/workflows/mcp.yml", ".github/workflows/foundry-harness.yml", ".github/workflows/new-one.yml"):
            self.after(path)
            self.assertEqual(self.decide(), (0, "harness=true"), path)
            self.repo.git("reset", "-q", "--hard", self.repo.base)

    def test_a_change_elsewhere_does_not(self):
        self.after("backend/main.go", "docs/infra/ansible/tcg/note.md", ".github/actions/x/action.yml")
        self.assertEqual(self.decide(), (0, "harness=false"))

    def test_moving_a_file_out_of_the_harness_counts(self):
        self.repo.write("infra/ansible/tcg/a.py")
        self.repo.base = self.repo.commit("add")
        self.repo.git("mv", "infra/ansible/tcg/a.py", "elsewhere.py")
        self.repo.commit("move")
        self.assertEqual(self.decide(), (0, "harness=true"))

    def test_deleting_a_harness_file_counts(self):
        self.repo.write("infra/ansible/tcg/a.py")
        self.repo.base = self.repo.commit("add")
        self.repo.git("rm", "-q", "infra/ansible/tcg/a.py")
        self.repo.commit("delete")
        self.assertEqual(self.decide(), (0, "harness=true"))

    def test_without_a_usable_base_everything_runs(self):
        self.after("backend/main.go")
        for base in ("", ZERO, "f" * 40, "not-a-sha"):
            self.assertEqual(self.decide(base=base), (0, "harness=true"), repr(base))

    def test_a_dispatch_runs_everything(self):
        self.after("backend/main.go")
        self.assertEqual(self.decide("workflow_dispatch"), (0, "harness=true"))

    def test_an_unknown_event_runs_everything(self):
        self.after("backend/main.go")
        self.assertEqual(self.decide("schedule"), (0, "harness=true"))

    def test_outside_a_repository_everything_runs(self):
        with tempfile.TemporaryDirectory() as bare:
            self.assertEqual(run("changes", "--event", "push", "--base", self.repo.base, cwd=bare), (0, "harness=true"))

    def test_without_git_everything_runs(self):
        self.after("backend/main.go")
        env = dict(os.environ, PATH="/nonexistent")
        self.assertEqual(run("changes", "--event", "push", "--base", self.repo.base, cwd=self.tmp.name, env=env), (0, "harness=true"))

    def test_bad_arguments_run_everything(self):
        code, out = run("changes", cwd=self.tmp.name)
        self.assertEqual(out, "harness=true")


class Gate(unittest.TestCase):
    def gate(self, event="push", harness="true", changes="success", test="success", mutations="success"):
        return run("gate", "--event", event, "--harness", harness, "--changes", changes, "--test", test, "--mutations", mutations)[0]

    def test_everything_green_passes(self):
        self.assertEqual(self.gate(), 0)

    def test_a_pull_request_does_not_need_the_shards(self):
        self.assertEqual(self.gate("pull_request", mutations="skipped"), 0)

    def test_a_change_outside_the_harness_passes_with_everything_skipped(self):
        for event in ("pull_request", "merge_group", "push"):
            self.assertEqual(self.gate(event, harness="false", test="skipped", mutations="skipped"), 0, event)

    def test_skipped_shards_fail_outside_a_pull_request(self):
        for event in ("push", "merge_group", "workflow_dispatch"):
            self.assertNotEqual(self.gate(event, mutations="skipped"), 0, event)

    def test_skipped_tests_fail_when_the_harness_changed(self):
        for event in ("pull_request", "push"):
            self.assertNotEqual(self.gate(event, test="skipped", mutations="skipped"), 0, event)

    def test_a_failed_or_cancelled_job_fails(self):
        for field in ("changes", "test", "mutations"):
            for result in ("failure", "cancelled"):
                self.assertNotEqual(self.gate(**{field: result}), 0, (field, result))

    def test_a_cancelled_job_fails_whatever_was_skipped(self):
        self.assertNotEqual(self.gate("pull_request", harness="false", test="cancelled", mutations="skipped"), 0)
        self.assertNotEqual(self.gate("pull_request", mutations="cancelled"), 0)
        self.assertNotEqual(self.gate("push", harness="false", test="skipped", mutations="cancelled"), 0)

    def test_a_decision_that_is_missing_fails_closed(self):
        for harness in ("", "maybe"):
            self.assertNotEqual(self.gate("push", harness=harness, test="skipped", mutations="skipped"), 0, repr(harness))
            self.assertEqual(self.gate("push", harness=harness), 0, repr(harness))

    def test_a_changes_job_that_did_not_succeed_fails(self):
        for result in ("skipped", ""):
            self.assertNotEqual(self.gate(changes=result, harness="false", test="skipped", mutations="skipped"), 0, repr(result))

    def test_missing_arguments_fail(self):
        self.assertNotEqual(run("gate")[0], 0)


if __name__ == "__main__":
    unittest.main()
