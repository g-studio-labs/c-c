"""Renders the role's templates with an invented prefix and checks what the host would get.

Needs ansible-playbook: set ANSIBLE_PLAYBOOK, or have it on PATH.
"""
import glob
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROLE = os.path.dirname(HERE)
ROLES = ("builder", "listener", "orchestrator", "reviewer")


def ansible():
    return os.environ.get("ANSIBLE_PLAYBOOK") or shutil.which("ansible-playbook")


def read(path):
    with open(path) as f:
        return f.read()


@unittest.skipUnless(ansible(), "ansible-playbook not found: set ANSIBLE_PLAYBOOK")
class Rendered(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.out = cls.tmp.name
        res = subprocess.run([ansible(), "-e", "out=" + cls.out, os.path.join(ROLE, "tests/render/render.yml")], capture_output=True, text=True,
                             env=dict(os.environ, ANSIBLE_NOCOLOR="1", ANSIBLE_LOCALHOST_WARNING="False", ANSIBLE_INVENTORY_UNPARSED_WARNING="False"))
        if res.returncode != 0:
            cls.tmp.cleanup()
            raise RuntimeError(res.stdout + res.stderr)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def profile(self, role):
        return json.loads(read("%s/profiles/%s.json" % (self.out, role)))

    def test_every_role_has_a_profile_that_denies_by_default_and_wires_the_four_hooks(self):
        for role in ROLES:
            p = self.profile(role)
            self.assertEqual(p["permissions"]["defaultMode"], "dontAsk")
            self.assertEqual(sorted(p["hooks"]), ["PermissionRequest", "PreToolUse", "SessionEnd", "Stop"])
            for event, entries in p["hooks"].items():
                self.assertIn("/srv/acme/opt/hooks/guard.py " + event, entries[0]["hooks"][0]["command"])
            self.assertEqual(p["env"]["SESSION_ROLE"], role)
            self.assertEqual(p["env"]["SESSION_ROOT"], "/srv/acme")
            for rule in ("Bash(sudo:*)", "Read(/etc/acme/**)", "Edit(/srv/acme/opt/**)", "Bash(basecamp comments create:*)", "Bash(git commit --no-gpg-sign:*)"):
                self.assertIn(rule, p["permissions"]["deny"], (role, rule))

    def test_a_reviewer_cannot_write_and_the_orchestrator_does_not_edit(self):
        reviewer = self.profile("reviewer")["permissions"]["allow"]
        for tool in ("Edit", "Write", "MultiEdit", "Bash"):
            self.assertNotIn(tool, reviewer)
        for tool in ("Edit", "Write", "MultiEdit"):
            self.assertNotIn(tool, self.profile("orchestrator")["permissions"]["allow"])
        self.assertIn("Edit", self.profile("builder")["permissions"]["allow"])

    def test_supabase_is_allowed_per_project_and_read_only(self):
        self.assertIn("mcp__supabase-demo", self.profile("builder")["permissions"]["allow"])
        self.assertNotIn("mcp__supabase", self.profile("builder")["permissions"]["allow"])
        self.assertNotIn("mcp__supabase-demo", self.profile("listener")["permissions"]["allow"])
        servers = json.loads(read(self.out + "/mcp.json"))["mcpServers"]
        self.assertTrue(servers["supabase-demo"]["url"].endswith("&read_only=true"))
        self.assertEqual(servers["cac"]["command"], "/srv/acme/opt/bin/cac-mcp")
        self.assertNotIn("Bearer eyJ", read(self.out + "/mcp.json"))

    def test_every_user_service_waits_for_the_claude_token(self):
        services = sorted(glob.glob(self.out + "/units/*.service"))
        names = {os.path.basename(s) for s in services}
        self.assertEqual(names, {"round.service", "audit.service", "cac-listen.service", "router.service", "outbox.service", "apply.service"} )
        for path in services:
            if os.path.basename(path) == "apply.service":
                continue
            self.assertIn("ConditionPathExists=%h/.config/acme/claude-token\n", read(path), path)

    def test_the_listener_and_router_start_when_the_token_appears(self):
        path = read(self.out + "/units/token.path")
        self.assertIn("PathExists=%h/.config/acme/claude-token", path)
        self.assertIn("Unit=acme-harness.target", path)
        target = read(self.out + "/units/harness.target")
        self.assertIn("acme-cac-listen.service", target)
        self.assertIn("acme-router.service", target)

    def test_the_timers_and_services_run_through_the_watchdog_with_the_prefix(self):
        self.assertIn("watchdog.py -- /srv/acme/opt/bin/acme-round", read(self.out + "/units/round.service"))
        self.assertIn("watchdog.py -- /srv/acme/opt/bin/acme-audit-run", read(self.out + "/units/audit.service"))
        self.assertIn("OnCalendar=Mon *-*-* 06:00:00 UTC", read(self.out + "/units/audit.timer"))
        self.assertIn("--consumer acme-router", read(self.out + "/units/router.service"))

    def test_the_apply_service_runs_as_its_own_user_and_reads_the_credentials_file(self):
        s = read(self.out + "/units/apply.service")
        for line in ("User=acme-apply", "EnvironmentFile=-/etc/acme/apply.env", "NoNewPrivileges=true", "ProtectSystem=strict", "ExecStart=/usr/bin/python3 -I /opt/acme-apply/apply_queue.py"):
            self.assertIn(line, s)
        self.assertIn("PathExistsGlob=/srv/acme/shared/apply-queue/pending/*/READY", read(self.out + "/units/apply.path"))

    def test_no_rendered_file_names_a_literal_prefix_of_the_base(self):
        for path in glob.glob(self.out + "/**/*", recursive=True):
            if os.path.isfile(path):
                text = read(path)
                self.assertFalse(re.search(r"\b(fleet|foundry)\b", text, re.I), path)

    def test_signing_is_on_by_default(self):
        g = read(self.out + "/gitconfig")
        self.assertRegex(g, r"\[commit\]\s+gpgsign = true")
        self.assertRegex(g, r"\[tag\]\s+gpgsign = true")
        for line in ("format = ssh", "signingkey = /srv/acme/home/acme-ann/.ssh/acme_signing.pub", "acme-ann@users.noreply.invalid"):
            self.assertIn(line, g)

    def test_the_policy_reaches_the_claude_md_and_the_round_prompt(self):
        for name in ("CLAUDE.md", "round.md"):
            text = read(self.out + "/" + name)
            for phrase in ("DWIT decides everything technical, and reports it",
                           "A broad yes from the client counts for the whole recommendation",
                           "02c04eea",
                           "do not ask again point by point",
                           "1. money", "2. scope", "3. deleting client data", "4. messages to the client", "5. accounts only TCG can open",
                           "context.checked"):
                self.assertIn(phrase, text, (name, phrase))
        self.assertIn("/srv/acme/shared/apply-queue/pending", read(self.out + "/CLAUDE.md"))
        self.assertIn("/srv/acme/shared/inbox", read(self.out + "/round.md"))

    def test_the_audit_prompt_only_proposes(self):
        text = read(os.path.join(ROLE, "files/audit.md"))
        for phrase in ("only proposals", "You do not edit memory, hooks, skills", "Auditoría semanal de comportamiento", "carries its evidence", "memory line", "hook rule", "skill edit"):
            self.assertIn(phrase, text)

    def test_the_env_file_carries_no_secret(self):
        env = read(self.out + "/harness.env")
        self.assertNotRegex(env, r"(?i)token=|password|secret|op://")


if __name__ == "__main__":
    unittest.main()
