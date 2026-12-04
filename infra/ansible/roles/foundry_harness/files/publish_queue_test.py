import json
import os
import stat
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import publish_queue as q  # noqa: E402

URL = "https://acme-demo.basecamp.com/1/buckets/2/messages/3"


class Fake:
    def __init__(self, code=0, out="published\n"):
        self.calls, self.code, self.out = [], code, out

    def __call__(self, argv, **kw):
        self.calls.append(argv)
        return type("R", (), {"returncode": self.code, "stdout": self.out, "stderr": ""})()


class Publish(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR"))
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        q.QUEUE, q.STAGE, q.SCRIPT = t + "/queue", t + "/stage", t + "/publish.sh"
        os.makedirs(q.QUEUE + "/pending")
        with open(q.SCRIPT, "w") as f:
            f.write("#!/bin/sh\n")

    def job(self, name="j1", job=None, files=None, ready=True):
        d = "%s/pending/%s" % (q.QUEUE, name)
        os.makedirs(d)
        job = {"url": URL, "draft": "draft.md", "evidence": "evidence.md", "task": "proj-12"} if job is None else job
        files = {"draft.md": "Hola", "evidence.md": "ok"} if files is None else files
        with open(d + "/job.json", "w") as f:
            json.dump(job, f)
        for n, c in files.items():
            with open(d + "/" + n, "w") as f:
                f.write(c)
        if ready:
            open(d + "/READY", "w").close()
        return d

    def result(self, where):
        with open(where + "/result.txt") as f:
            return f.read()

    def test_a_good_package_calls_the_script_with_the_exact_argument_list_and_the_seen_time(self):
        d, run = self.job(), Fake()
        where, status = q.process(d, run=run, now=lambda: "2026-12-03T10:00:00Z")
        self.assertEqual(status, "ok")
        argv = run.calls[0]
        self.assertEqual(argv[0], q.SCRIPT)
        self.assertEqual((argv[1], argv[4], argv[5], argv[6]), (URL, "proj-12", "--seen", "2026-12-03T10:00:00Z"))
        self.assertEqual(os.path.basename(argv[2]), "draft.md")
        self.assertEqual(os.path.basename(argv[3]), "evidence.md")
        self.assertEqual(self.result(where), "published\n")
        self.assertFalse(os.path.exists(d))

    def test_a_failing_script_lands_in_failed_with_its_output(self):
        where, status = q.process(self.job(), run=Fake(1, "lint: mention missing\n"))
        self.assertEqual(status, "failed")
        self.assertIn("/failed/", where)
        self.assertIn("mention missing", self.result(where))

    def test_every_refusal_reason_never_reaches_the_script(self):
        cases = {
            "not a basecamp url": dict(job={"url": "https://evil.example/x", "draft": "draft.md", "evidence": "evidence.md", "task": "proj-12"}),
            "url with options": dict(job={"url": "--help", "draft": "draft.md", "evidence": "evidence.md", "task": "proj-12"}),
            "bad task": dict(job={"url": URL, "draft": "draft.md", "evidence": "evidence.md", "task": "-x --seen"}),
            "draft path escapes": dict(job={"url": URL, "draft": "../draft.md", "evidence": "evidence.md", "task": "proj-12"}),
            "draft starts with a dash": dict(job={"url": URL, "draft": "-draft.md", "evidence": "evidence.md", "task": "proj-12"}),
            "evidence missing": dict(files={"draft.md": "Hola"}),
            "draft empty": dict(files={"draft.md": "", "evidence.md": "ok"}),
            "draft too large": dict(files={"draft.md": "x" * (q.MAX_BYTES + 1), "evidence.md": "ok"}),
            "job is a list": dict(job=[]),
            "draft is an absolute path": dict(job={"url": URL, "draft": "/etc/hostname", "evidence": "evidence.md", "task": "proj-12"}),
        }
        for name, kw in cases.items():
            run = Fake()
            where, status = q.process(self.job(name=name.replace(" ", "-"), **kw), run=run)
            self.assertEqual((status, run.calls), ("refused", []), name)
            self.assertIn("REFUSED", self.result(where), name)

    def test_without_a_publish_script_nothing_runs(self):
        os.remove(q.SCRIPT)
        run = Fake()
        self.assertEqual(q.process(self.job(), run=run)[1], "refused")
        self.assertEqual(run.calls, [])

    def test_a_symlink_in_a_package_is_refused_and_not_followed(self):
        d = self.job()
        os.symlink("/etc/hostname", d + "/extra")
        run = Fake()
        self.assertEqual(q.process(d, run=run)[1], "refused")
        self.assertEqual(run.calls, [])

    def test_a_file_swapped_for_a_link_after_the_check_is_not_followed(self):
        d = self.tmp.name + "/race"
        os.makedirs(d)
        secret = self.tmp.name + "/secret.txt"
        with open(secret, "w") as f:
            f.write("do not copy")
        os.symlink(secret, d + "/draft.md")

        class Entry:
            name, path = "draft.md", d + "/draft.md"

            def is_symlink(self):
                return False

            def is_dir(self, follow_symlinks=True):
                return False

        class Scan:
            def __enter__(self):
                return iter([Entry()])

            def __exit__(self, *a):
                return False

        with unittest.mock.patch.object(q.os, "scandir", lambda path: Scan()):
            with self.assertRaises(q.Refused):
                q.copy_tree(d, self.tmp.name + "/copy")
        self.assertFalse(os.path.exists(self.tmp.name + "/copy/draft.md"))

    def test_a_pipe_in_a_package_is_refused_without_blocking(self):
        d = self.job()
        os.mkfifo(d + "/pipe")
        self.assertEqual(q.process(d, run=Fake())[1], "refused")

    def test_main_removes_a_symlinked_job_and_skips_unready_ones(self):
        self.job("unready", ready=False)
        target = self.tmp.name + "/elsewhere"
        os.makedirs(target)
        open(target + "/READY", "w").close()
        os.symlink(target, q.QUEUE + "/pending/link")
        self.assertEqual(q.main(), 0)
        self.assertFalse(os.path.lexists(q.QUEUE + "/pending/link"))
        self.assertEqual(os.listdir(q.QUEUE + "/failed") if os.path.isdir(q.QUEUE + "/failed") else [], [], "the link was removed, not processed")
        self.assertTrue(os.path.exists(q.QUEUE + "/pending/unready"))
        self.assertTrue(os.path.exists(target + "/READY"))

    def test_a_folder_in_a_package_is_refused(self):
        d = self.job()
        os.makedirs(d + "/sub")
        self.assertEqual(q.process(d, run=Fake())[1], "refused")

    def test_a_job_that_cannot_be_settled_loses_its_ready_marker(self):
        d = self.job()
        with unittest.mock.patch.object(q, "settle", side_effect=OSError("disk full")):
            q.main()
        self.assertFalse(os.path.exists(d + "/READY"))

    def test_the_staging_copy_is_private_and_removed(self):
        run = Fake()
        q.process(self.job(), run=run)
        self.assertEqual(os.listdir(q.STAGE), [])
        self.assertEqual(stat.S_IMODE(os.stat(q.STAGE).st_mode), 0o700)


if __name__ == "__main__":
    unittest.main()
