import json
import os
import stat
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "prod-apply.sh")

FAKE_CURL = r"""#!/bin/bash
body=$(cat)
echo "$body" >> "$FAKE_DIR/calls.log"
case "$body" in
  *APPLYMARK*)
    n=$(cat "$FAKE_DIR/applied" 2>/dev/null || echo 0)
    if [ "$n" -ge 1 ] && [ -n "${FAIL_REAPPLY:-}" ]; then echo '{"message":"relation already exists, error"}'; exit 0; fi
    if [ "$n" -eq 0 ] || [ -n "${CHANGE_ON_REAPPLY:-}" ]; then echo $((n + 1)) > "$FAKE_DIR/applied"; else echo "$n" > "$FAKE_DIR/applied"; fi
    echo '[]';;
  *VERIFYMARK*) echo "[{\"rows\": $(cat "$FAKE_DIR/applied" 2>/dev/null || echo 0)}]";;
  *) echo '[]';;
esac
"""


def read(path):
    with open(path) as f:
        return f.read()


class ProdApply(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        for d in ("bin", "pkg", "home", "run"):
            os.makedirs(os.path.join(t, d))
        with open(t + "/bin/curl", "w") as f:
            f.write(FAKE_CURL)
        os.chmod(t + "/bin/curl", 0o755)
        for name, text in {"apply.sql": "-- APPLYMARK dwit_backup.t\nselect 1;", "restore.sql": "select 'RESTOREMARK';", "verify.sql": "select 'VERIFYMARK';"}.items():
            with open(os.path.join(t, "pkg", name), "w") as f:
                f.write(text)
        with open(t + "/run/prod-apply-full.token", "w") as f:
            f.write("fake-token")
        self.env = dict(os.environ, PATH=t + "/bin:" + os.environ["PATH"], FAKE_DIR=t, XDG_RUNTIME_DIR=t + "/run", PROD_APPLY_HOME=t + "/home")

    def run_script(self, *extra, env=None):
        res = subprocess.run(["bash", SCRIPT, "abcdefghijklmnopqrst", self.tmp.name + "/pkg", "proj-12", *extra],
                             capture_output=True, text=True, env=dict(self.env, **(env or {})))
        lines = [json.loads(l) for l in read(self.tmp.name + "/home/runs.jsonl").splitlines()] if os.path.exists(self.tmp.name + "/home/runs.jsonl") else []
        return res, lines

    def installed(self, name, user):
        """The script installed beside a required-user file, as the role does."""
        d = self.tmp.name + "/installed"
        os.makedirs(d, exist_ok=True)
        with open(d + "/" + name, "w") as f:
            f.write(read(os.path.join(HERE, name)))
        with open(d + "/required-user", "w") as f:
            f.write(user + "\n")
        return d + "/" + name

    def test_a_script_installed_for_another_user_refuses_before_anything_is_sent(self):
        me = subprocess.run(["id", "-un"], capture_output=True, text=True).stdout.strip()
        script = self.installed("prod-apply.sh", me + "-not")
        res = subprocess.run(["bash", script, "abcdefghijklmnopqrst", self.tmp.name + "/pkg", "proj-12"], capture_output=True, text=True, env=self.env)
        self.assertEqual(res.returncode, 2)
        self.assertIn("runs only as", res.stderr)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))
        script = self.installed("prod-apply.sh", me)
        res = subprocess.run(["bash", script, "abcdefghijklmnopqrst", self.tmp.name + "/pkg", "proj-12"], capture_output=True, text=True, env=self.env)
        self.assertEqual(res.returncode, 0, res.stderr)

    def test_the_function_deploy_script_refuses_any_other_user_too(self):
        me = subprocess.run(["id", "-un"], capture_output=True, text=True).stdout.strip()
        script = self.installed("prod-deploy-fn.sh", me + "-not")
        res = subprocess.run(["bash", script, "abcdefghijklmnopqrst", "fn", self.tmp.name + "/pkg", "proj-12", "dry-run"], capture_output=True, text=True, env=self.env)
        self.assertEqual(res.returncode, 2)
        self.assertIn("runs only as", res.stderr)

    def test_runs_apply_twice_then_verify_and_logs_one_line(self):
        res, lines = self.run_script()
        self.assertEqual(res.returncode, 0, res.stderr)
        calls = read(self.tmp.name + "/calls.log")
        self.assertEqual(calls.count("APPLYMARK"), 2)
        self.assertEqual(len(lines), 1)
        self.assertEqual(lines[0]["status"], "ok")
        self.assertEqual(len(lines[0]["sha256"].split(",")), 3)

    def test_a_reapply_that_errors_fails_the_run(self):
        res, lines = self.run_script(env={"FAIL_REAPPLY": "1"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "reapply-failed")

    def test_a_reapply_that_changes_what_verify_sees_fails_the_run(self):
        res, lines = self.run_script(env={"CHANGE_ON_REAPPLY": "1"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "reapply-changed-state")

    def test_restore_runs_restore_then_verify_and_never_apply(self):
        res, lines = self.run_script("restore")
        self.assertEqual(res.returncode, 0, res.stderr)
        calls = read(self.tmp.name + "/calls.log")
        self.assertNotIn("APPLYMARK", calls)
        self.assertEqual(lines[0]["mode"], "restore")

    def test_every_call_is_wrapped_in_one_transaction(self):
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 0, res.stderr)
        calls = read(self.tmp.name + "/calls.log")
        bodies = [json.loads(b)["query"] for b in calls.splitlines() if b.strip()]
        self.assertEqual(len(bodies), 4)
        for body in bodies:
            self.assertTrue(body.startswith("begin;\n"), body)
            self.assertTrue(body.rstrip().endswith("commit;"), body)
            self.assertEqual(body.count("begin;"), 1)

    def test_restore_is_wrapped_too(self):
        self.run_script("restore")
        for line in read(self.tmp.name + "/calls.log").splitlines():
            self.assertTrue(json.loads(line)["query"].startswith("begin;\n"))

    def test_the_log_line_says_how_the_package_was_rehearsed(self):
        _, lines = self.run_script(env={"PROD_APPLY_ENSAYO": "static-only"})
        self.assertEqual(lines[0]["ensayo"], "static-only")

    def test_a_package_missing_a_file_is_refused_before_anything_is_sent(self):
        os.remove(self.tmp.name + "/pkg/restore.sql")
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 2)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_the_key_is_never_printed(self):
        res, _ = self.run_script()
        self.assertNotIn("fake-token", res.stdout + res.stderr)


if __name__ == "__main__":
    unittest.main()
