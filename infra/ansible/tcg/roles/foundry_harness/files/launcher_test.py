"""The <prefix>-claude launcher, run the way a systemd user unit runs it: a bare PATH and a native install in ~/.local/bin."""
import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))


class Launcher(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = os.path.join(self.tmp.name, "acme")
        self.home = os.path.join(root, "home", "acme-ann")
        for d in ("opt/bin", "opt/profiles", "opt/env", "home/acme-ann/.local/bin", "home/acme-ann/.config/acme"):
            os.makedirs(os.path.join(root, d))
        self.launcher = os.path.join(root, "opt/bin/acme-claude")
        shutil.copy(os.path.join(HERE, "claude"), self.launcher)
        with open(os.path.join(root, "opt/profiles/builder.json"), "w") as f:
            f.write("{}")
        with open(os.path.join(root, "opt/env/harness.env"), "w") as f:
            f.write("CAC_URL=https://cac.invalid\n")
        with open(os.path.join(self.home, ".config/acme/local.env"), "w") as f:
            f.write("GH_TOKEN=ghp_invented\n")
        stub = os.path.join(self.home, ".local/bin/claude")
        with open(stub, "w") as f:
            f.write('#!/bin/sh\necho "args=$*"\necho "token=$CLAUDE_CODE_OAUTH_TOKEN"\necho "gh=$GH_TOKEN"\necho "cac=$CAC_URL"\n')
        os.chmod(stub, 0o755)
        self.token = os.path.join(self.home, ".config/acme/claude-token")

    def tearDown(self):
        self.tmp.cleanup()

    def run_launcher(self, *args):
        env = {"HOME": self.home, "PATH": "/usr/bin:/bin"}
        return subprocess.run(["/bin/bash", self.launcher, *args], capture_output=True, text=True, env=env)

    def test_with_its_token_it_runs_the_native_install_with_the_profile_and_the_env_files(self):
        with open(self.token, "w") as f:
            f.write("sk-ant-oat-invented")
        res = self.run_launcher("builder", "-p", "hi")
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("token=sk-ant-oat-invented", res.stdout)
        self.assertIn("gh=ghp_invented", res.stdout)
        self.assertIn("cac=https://cac.invalid", res.stdout)
        self.assertRegex(res.stdout, r"args=--settings \S+/opt/profiles/builder.json --mcp-config \S+/.config/acme/mcp.json -p hi")

    def test_without_its_token_it_waits(self):
        res = self.run_launcher("builder")
        self.assertEqual(res.returncode, 3)
        self.assertIn("waiting for token", res.stderr)

    def test_an_unknown_role_is_refused(self):
        res = self.run_launcher("intruder")
        self.assertEqual(res.returncode, 2)


if __name__ == "__main__":
    unittest.main()
