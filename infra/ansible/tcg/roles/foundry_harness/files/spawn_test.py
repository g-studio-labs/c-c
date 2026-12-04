"""<prefix>-spawn: each session the round starts is its own systemd user unit, so it outlives the round, and a name
already running is not started twice. systemctl and systemd-run are stubs that log their arguments."""
import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SPAWN = os.path.join(HERE, "spawn")

STUB = """#!/bin/sh
echo "$(basename "$0") $*" >> "$STUB_LOG"
if [ "$(basename "$0")" = systemctl ] && [ "$1" = --user ] && [ "$2" = is-active ]; then
  echo "${STUB_STATE:-inactive}"; [ "${STUB_STATE:-inactive}" = active ]; exit $?
fi
exit 0
"""


class Spawn(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = self.tmp.name
        root = os.path.join(t, "acme")
        for d in ("opt/bin", "stubs", "work"):
            os.makedirs(os.path.join(root if d.startswith("opt") else t, d))
        self.spawn = os.path.join(root, "opt/bin/acme-spawn")
        shutil.copy(SPAWN, self.spawn)
        for name in ("systemctl", "systemd-run"):
            with open(os.path.join(t, "stubs", name), "w") as f:
                f.write(STUB)
            os.chmod(os.path.join(t, "stubs", name), 0o755)
        self.brief = os.path.join(t, "work", "brief-636.md")
        with open(self.brief, "w") as f:
            f.write("Do the thing.\n")
        self.log = os.path.join(t, "calls.log")

    def run_spawn(self, *args, state="inactive"):
        env = {"PATH": self.tmp.name + "/stubs:/usr/bin:/bin", "STUB_LOG": self.log, "STUB_STATE": state, "HOME": self.tmp.name}
        res = subprocess.run(["/bin/bash", self.spawn, *args], capture_output=True, text=True, env=env, cwd=self.tmp.name + "/work")
        calls = open(self.log).read().splitlines() if os.path.exists(self.log) else []
        return res, calls

    def test_a_builder_starts_as_its_own_unit_that_the_round_does_not_own(self):
        res, calls = self.run_spawn("builder", "636", self.brief)
        self.assertEqual(res.returncode, 0, res.stderr)
        run = [c for c in calls if c.startswith("systemd-run ")]
        self.assertEqual(len(run), 1, calls)
        self.assertIn("--user --unit=acme-builder-636 --collect", run[0])
        self.assertIn("--property=WorkingDirectory=" + self.tmp.name + "/work", run[0])
        self.assertIn(os.path.join(self.tmp.name, "acme/opt/bin/acme-claude") + " builder " + self.brief, run[0],
                      "the launcher with the role, and the brief path on the command line, so the session can be found by it")

    def test_a_unit_has_the_same_runtime_bound_the_round_had_and_a_bounded_stop(self):
        round_unit = open(os.path.join(HERE, "..", "templates", "round.service.j2")).read()
        bound = [l.split("=", 1)[1] for l in round_unit.splitlines() if l.startswith("TimeoutStartSec=")][0]
        res, calls = self.run_spawn("builder", "636", self.brief)
        run = [c for c in calls if c.startswith("systemd-run ")][0]
        self.assertIn("--property=RuntimeMaxSec=" + bound, run, "a stuck session must hit the bound and leave the name free")
        self.assertRegex(run, r"--property=TimeoutStopSec=\d+", "a unit that ignores SIGTERM must not stay deactivating forever")

    def test_the_unit_stays_in_the_user_manager_and_its_default_slice(self):
        res, calls = self.run_spawn("builder", "636", self.brief)
        run = [c for c in calls if c.startswith("systemd-run ")][0]
        self.assertIn("systemd-run --user ", run)
        self.assertNotIn("--slice", run)
        self.assertNotIn("--system", run)
        self.assertNotIn("--scope", run)

    def test_a_name_already_running_is_not_started_again(self):
        res, calls = self.run_spawn("builder", "636", self.brief, state="active")
        self.assertEqual(res.returncode, 4)
        self.assertIn("already running: acme-builder-636", res.stderr)
        self.assertFalse([c for c in calls if c.startswith("systemd-run ")], calls)

    def test_a_finished_or_failed_unit_of_the_same_name_is_cleared_and_started_again(self):
        res, calls = self.run_spawn("reviewer", "pr-16", self.brief, state="failed")
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("systemctl --user reset-failed acme-reviewer-pr-16", calls)
        self.assertTrue([c for c in calls if c.startswith("systemd-run ") and "--unit=acme-reviewer-pr-16" in c], calls)

    def test_only_session_roles_and_plain_names_are_accepted(self):
        for args in (("orchestrator", "1", self.brief), ("listener", "1", self.brief), ("builder", "../x", self.brief),
                     ("builder", "A B", self.brief), ("builder", "-x", self.brief), ("builder", "636", self.brief + ".missing")):
            res, calls = self.run_spawn(*args)
            self.assertEqual(res.returncode, 2, args)
            self.assertFalse([c for c in calls if c.startswith("systemd-run ")], args)

    def test_the_round_prompt_says_to_start_sessions_with_spawn(self):
        prompt = open(os.path.join(HERE, "policy.md")).read()
        self.assertIn("<prefix>-spawn <role> <name> <brief-file>", prompt)
        self.assertIn("journalctl --user -u <prefix>-builder-<name>", prompt)


if __name__ == "__main__":
    unittest.main()
