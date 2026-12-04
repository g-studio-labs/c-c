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

    def test_the_script_itself_refuses_an_apply_without_backup_or_that_drops_a_live_table(self):
        for text, why in (("select 1;", "dwit_backup"), ("-- dwit_backup.t\ndrop table public.items;", "drops or truncates")):
            with open(self.tmp.name + "/pkg/apply.sql", "w") as f:
                f.write(text)
            res, _ = self.run_script()
            self.assertEqual(res.returncode, 2)
            self.assertIn(why, res.stderr)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_the_key_is_never_printed(self):
        res, _ = self.run_script()
        self.assertNotIn("fake-token", res.stdout + res.stderr)


if __name__ == "__main__":
    unittest.main()
