import json
import os
import stat
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fleet_apply_queue as q  # noqa: E402

REF = "abcdefghijklmnopqrst"


class Queue(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        q.QUEUE = self.tmp.name + "/queue"
        q.SCRIPTS = self.tmp.name + "/scripts"
        os.makedirs(q.SCRIPTS)
        for name in ("prod-apply.sh", "prod-deploy-fn.sh"):
            p = os.path.join(q.SCRIPTS, name)
            with open(p, "w") as f:
                f.write('#!/bin/sh\necho "$@" > "$(dirname "$0")/last-%s"\n[ -z "$FAIL" ]\n' % name)
            os.chmod(p, os.stat(p).st_mode | stat.S_IXUSR)

    def job(self, name, job, ready=True, files=()):
        d = os.path.join(q.QUEUE, "pending", name)
        os.makedirs(d)
        with open(d + "/job.json", "w") as f:
            json.dump(job, f)
        for rel in files:
            os.makedirs(os.path.dirname(os.path.join(d, rel)), exist_ok=True)
            open(os.path.join(d, rel), "w").close()
        if ready:
            open(d + "/READY", "w").close()
        return d

    def last(self, script):
        with open(os.path.join(q.SCRIPTS, "last-" + script)) as f:
            return f.read().split()

    def test_a_ready_sql_package_runs_prod_apply_and_lands_in_done(self):
        d = self.job("a", {"kind": "sql", "ref": REF, "task": "proj-12"})
        q.main()
        self.assertEqual(self.last("prod-apply.sh"), [REF, d, "proj-12"])
        self.assertEqual(len(os.listdir(q.QUEUE + "/done")), 1)
        self.assertFalse(os.path.exists(d))

    def test_a_restore_job_passes_restore(self):
        self.job("a", {"kind": "sql", "ref": REF, "task": "proj-12", "mode": "restore"})
        q.main()
        self.assertEqual(self.last("prod-apply.sh")[-1], "restore")

    def test_a_package_not_marked_ready_is_left_alone(self):
        d = self.job("a", {"kind": "sql", "ref": REF, "task": "proj-12"}, ready=False)
        q.main()
        self.assertTrue(os.path.isdir(d))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))

    def test_a_failing_script_sends_the_job_to_failed_with_its_output(self):
        self.job("a", {"kind": "sql", "ref": REF, "task": "proj-12"})
        os.environ["FAIL"] = "1"
        self.addCleanup(os.environ.pop, "FAIL")
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), 1)

    def test_a_job_that_does_not_validate_runs_nothing(self):
        bad = [
            {"kind": "sql", "ref": "x;rm -rf /", "task": "proj-12"},
            {"kind": "sql", "ref": REF, "task": "not a task"},
            {"kind": "sql", "ref": REF, "task": "proj-12", "mode": "drop"},
            {"kind": "shell", "ref": REF, "task": "proj-12"},
            {"kind": "fn", "ref": REF, "task": "proj-12", "function": "../x", "source": "src"},
            {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "../../etc"},
        ]
        for i, job in enumerate(bad):
            self.job("b%d" % i, job, files=["src/x"])
        q.main()
        self.assertEqual(len(os.listdir(q.QUEUE + "/failed")), len(bad))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-apply.sh"))
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))

    def test_a_symlink_cannot_point_the_source_outside_the_job(self):
        d = self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "f", "source": "link"})
        os.symlink("/etc", d + "/link")
        q.main()
        self.assertFalse(os.path.exists(q.SCRIPTS + "/last-prod-deploy-fn.sh"))

    def test_a_function_job_passes_function_source_and_mode(self):
        d = self.job("a", {"kind": "fn", "ref": REF, "task": "proj-12", "function": "my-fn", "source": "src", "mode": "dry-run"}, files=["src/x"])
        q.main()
        self.assertEqual(self.last("prod-deploy-fn.sh"), [REF, "my-fn", os.path.realpath(d) + "/src", "proj-12", "dry-run"])


if __name__ == "__main__":
    unittest.main()
