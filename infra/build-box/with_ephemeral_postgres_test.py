"""Tests for infra/build-box/with-ephemeral-postgres.sh: python3 -I infra/build-box/with_ephemeral_postgres_test.py"""

import concurrent.futures
import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
HELPER = os.path.join(HERE, "with-ephemeral-postgres.sh")


class EphemeralPostgresTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.ram_dir = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def run_helper(self, *cmd):
        env = {**os.environ, "PG_RAM_DIR": self.ram_dir}
        return subprocess.run(["bash", HELPER, *cmd], env=env, capture_output=True, text=True)

    def test_missing_command_exits_two(self):
        done = self.run_helper()
        self.assertEqual(done.returncode, 2)

    @unittest.skipUnless(shutil.which("initdb") and shutil.which("pg_ctl"), "PostgreSQL server binaries not installed")
    def test_runs_against_ephemeral_postgres_and_cleans_up_on_success(self):
        script = (
            'psql "host=$DB_HOST port=$DB_PORT user=$DB_USER password=$DB_PASSWORD dbname=$DB_NAME sslmode=$DB_SSLMODE" '
            '-Atc "SELECT current_setting(\'fsync\'), current_setting(\'synchronous_commit\'), datcollate, pg_encoding_to_char(encoding) FROM pg_database WHERE datname = current_database();"'
        )
        done = self.run_helper("bash", "-c", script)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(done.stdout.strip(), "off|off|C|UTF8")
        self.assertEqual(os.listdir(self.ram_dir), [], "ephemeral cluster directory leaked after exit")

    @unittest.skipUnless(shutil.which("initdb") and shutil.which("pg_ctl"), "PostgreSQL server binaries not installed")
    def test_preserves_exit_code_and_cleans_up_on_failure(self):
        done = self.run_helper("bash", "-c", "exit 7")
        self.assertEqual(done.returncode, 7)
        self.assertEqual(os.listdir(self.ram_dir), [], "ephemeral cluster directory leaked after failure")

    @unittest.skipUnless(shutil.which("initdb") and shutil.which("pg_ctl"), "PostgreSQL server binaries not installed")
    def test_concurrent_runs_do_not_collide(self):
        cmd = (
            'psql "host=$DB_HOST port=$DB_PORT user=$DB_USER password=$DB_PASSWORD dbname=$DB_NAME sslmode=$DB_SSLMODE" '
            '-Atc "SELECT current_database(), inet_server_port();"'
        )
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f1 = pool.submit(self.run_helper, "bash", "-c", cmd)
            f2 = pool.submit(self.run_helper, "bash", "-c", cmd)
            r1, r2 = f1.result(), f2.result()
        self.assertEqual(r1.returncode, 0, r1.stderr)
        self.assertEqual(r2.returncode, 0, r2.stderr)
        p1 = r1.stdout.strip().split("|")[1]
        p2 = r2.stdout.strip().split("|")[1]
        self.assertNotEqual(p1, p2, "concurrent runs bound the same port")
        self.assertEqual(os.listdir(self.ram_dir), [])

    @unittest.skipUnless(shutil.which("initdb") and shutil.which("pg_ctl"), "PostgreSQL server binaries not installed")
    def test_reaps_stale_cluster_after_sigkill_and_names_worktree(self):
        import signal
        import time

        ready_file = os.path.join(self.ram_dir, "ready.txt")
        env = {**os.environ, "PG_RAM_DIR": self.ram_dir, "CAC_WORKTREE": "wt-alpha"}
        proc = subprocess.Popen(
            ["bash", HELPER, "bash", "-c", f'echo "$DB_HOST:$DB_PORT" > "{ready_file}"; sleep 30'],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            for _ in range(100):
                if os.path.exists(ready_file):
                    break
                time.sleep(0.05)
            self.assertTrue(os.path.exists(ready_file), "ephemeral Postgres did not start")
            dirs = [d for d in os.listdir(self.ram_dir) if d.startswith("cac-pg-wt-alpha.")]
            self.assertEqual(len(dirs), 1)
            stale_dir = os.path.join(self.ram_dir, dirs[0])
            with open(os.path.join(stale_dir, "data", "postmaster.pid"), encoding="utf-8") as handle:
                pg_pid = int(handle.readline().strip())
            # Simulate SIGKILL on helper + postmaster leaving a leaked /dev/shm cluster behind.
            os.kill(proc.pid, signal.SIGKILL)
            os.kill(pg_pid, signal.SIGKILL)
            proc.wait(timeout=5)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
        self.assertTrue(os.path.exists(stale_dir))

        done = self.run_helper("bash", "-c", "true")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse(os.path.exists(stale_dir), "stale cluster directory from SIGKILL was not reaped")
        self.assertEqual([d for d in os.listdir(self.ram_dir) if d.startswith("cac-pg")], [])


if __name__ == "__main__":
    unittest.main()
