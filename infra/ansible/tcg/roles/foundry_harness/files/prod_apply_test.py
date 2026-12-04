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
  *SIZEMARK*) echo "[{\"bytes\": ${FAKE_BYTES-100}}]";;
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
        for name, text in {"apply.sql": "-- APPLYMARK dwit_backup.t\nselect 1;", "restore.sql": "select 'RESTOREMARK';", "verify.sql": "select 'VERIFYMARK';",
                     "auto-backup.sql": "select 'AUTOBACKUPMARK';", "auto-size.sql": "select 1 as bytes, 'SIZEMARK';", "restore-auto.sql": "select 'RESTOREAUTOMARK';"}.items():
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
        self.assertEqual(len(lines[0]["sha256"].split(",")), 5)

    def test_the_runner_backup_shares_the_first_applys_transaction_and_comes_first(self):
        res, lines = self.run_script(env={"PROD_APPLY_AUTO_STAMP": "20990101000000"})
        self.assertEqual(res.returncode, 0, res.stderr)
        bodies = [json.loads(b)["query"] for b in read(self.tmp.name + "/calls.log").splitlines() if b.strip()]
        first = [b for b in bodies if "APPLYMARK" in b][0]
        self.assertLess(first.index("AUTOBACKUPMARK"), first.index("APPLYMARK"))
        self.assertEqual(sum("AUTOBACKUPMARK" in b for b in bodies), 1, "the second apply must not copy again")
        self.assertEqual(lines[0]["auto"], "20990101000000")

    def test_a_backup_over_the_limit_refuses_before_the_package_runs(self):
        res, lines = self.run_script(env={"FAKE_BYTES": "1000", "PROD_APPLY_BACKUP_MAX_BYTES": "999"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "backup-too-large")
        self.assertNotIn("APPLYMARK", read(self.tmp.name + "/calls.log"))

    def test_a_backup_exactly_at_the_limit_runs(self):
        res, _ = self.run_script(env={"FAKE_BYTES": "999", "PROD_APPLY_BACKUP_MAX_BYTES": "999"})
        self.assertEqual(res.returncode, 0, res.stderr)

    def test_a_size_that_cannot_be_read_refuses_instead_of_guessing(self):
        res, lines = self.run_script(env={"FAKE_BYTES": ""})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "backup-size-unknown")
        self.assertNotIn("APPLYMARK", read(self.tmp.name + "/calls.log"))

    def test_restore_auto_runs_only_its_file_and_needs_nothing_else(self):
        for name in ("apply.sql", "restore.sql", "verify.sql", "auto-backup.sql", "auto-size.sql"):
            os.remove(self.tmp.name + "/pkg/" + name)
        res, lines = self.run_script("restore-auto")
        self.assertEqual(res.returncode, 0, res.stderr)
        calls = read(self.tmp.name + "/calls.log")
        self.assertIn("RESTOREAUTOMARK", calls)
        self.assertEqual(len(calls.splitlines()), 1)
        self.assertEqual(lines[0]["mode"], "restore-auto")

    def test_an_apply_without_the_runner_backup_is_refused_before_anything_is_sent(self):
        os.remove(self.tmp.name + "/pkg/auto-backup.sql")
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 2)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_an_unknown_mode_is_refused(self):
        res, _ = self.run_script("wipe")
        self.assertEqual(res.returncode, 2)

    def test_a_reapply_that_errors_fails_the_run(self):
        res, lines = self.run_script(env={"FAIL_REAPPLY": "1"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "reapply-failed")

    def test_a_reapply_that_changes_what_verify_sees_fails_the_run(self):
        res, lines = self.run_script(env={"CHANGE_ON_REAPPLY": "1"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "reapply-changed-state")

    def test_restore_runs_like_an_apply_with_the_runner_backup_and_never_runs_apply(self):
        res, lines = self.run_script("restore")
        self.assertEqual(res.returncode, 0, res.stderr)
        bodies = [json.loads(b)["query"] for b in read(self.tmp.name + "/calls.log").splitlines() if b.strip()]
        self.assertNotIn("APPLYMARK", " ".join(bodies))
        self.assertIn("SIZEMARK", bodies[0])
        self.assertLess(bodies[1].index("AUTOBACKUPMARK"), bodies[1].index("RESTOREMARK"))
        self.assertEqual(["RESTOREMARK" in b for b in bodies], [False, True, False, True, False])
        self.assertEqual(lines[0]["mode"], "restore")

    def test_a_restore_without_the_runner_backup_is_refused_before_anything_is_sent(self):
        os.remove(self.tmp.name + "/pkg/auto-backup.sql")
        res, _ = self.run_script("restore")
        self.assertEqual(res.returncode, 2)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_a_function_restore_from_outside_the_runner_backups_is_refused_before_anything_is_sent(self):
        os.makedirs(self.tmp.name + "/home/backups/abcdefghijklmnopqrst/fn")
        for src in (self.tmp.name + "/pkg", self.tmp.name + "/home/backups/abcdefghijklmnopqrst/other", self.tmp.name + "/home/backups/abcdefghijklmnopqrst/fn"):
            os.makedirs(src, exist_ok=True)
            res = subprocess.run(["bash", os.path.join(HERE, "prod-deploy-fn.sh"), "abcdefghijklmnopqrst", "fn", src, "proj-12", "restore"], capture_output=True, text=True, env=self.env)
            self.assertEqual(res.returncode, 2, src)
            self.assertIn("restore takes only a backup", res.stderr)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_every_call_is_wrapped_in_one_transaction(self):
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 0, res.stderr)
        calls = read(self.tmp.name + "/calls.log")
        bodies = [json.loads(b)["query"] for b in calls.splitlines() if b.strip()]
        self.assertEqual(len(bodies), 5)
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
