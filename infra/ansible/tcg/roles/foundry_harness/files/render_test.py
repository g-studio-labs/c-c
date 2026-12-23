"""Renders the role's templates with an invented prefix and checks what the host would get.

Needs ansible-playbook: set ANSIBLE_PLAYBOOK, or have it on PATH.
"""
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROLE = os.path.dirname(HERE)
ROLES = ("audit", "builder", "listener", "orchestrator", "reviewer")


def ansible():
    return os.environ.get("ANSIBLE_PLAYBOOK") or shutil.which("ansible-playbook")


def read(path):
    with open(path) as f:
        return f.read()


@unittest.skipUnless(ansible() or os.environ.get("CI") == "true", "ansible-playbook not found: set ANSIBLE_PLAYBOOK")
class Rendered(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not ansible():
            raise RuntimeError("ansible-playbook not found and CI=true: install ansible-core instead of skipping")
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

    def test_every_role_has_a_profile_that_denies_by_default_and_carries_no_hooks(self):
        for role in ROLES:
            p = self.profile(role)
            self.assertEqual(p["permissions"]["defaultMode"], "dontAsk")
            self.assertNotIn("hooks", p)
            self.assertEqual(p["env"], {"DISABLE_AUTOUPDATER": "1", "SESSION_ROLE": role})
            for rule in ("Bash(sudo:*)", "Read(//etc/acme/**)", "Edit(//srv/acme/opt/**)", "Edit(//srv/acme/shared/claude/**)", "Bash(basecamp:*)", "Bash(git commit --no-gpg-sign:*)",
                         "Edit(//srv/acme/home/*/.claude/projects/**)", "Edit(//srv/acme/home/*/.claude/settings*.json)"):
                self.assertIn(rule, p["permissions"]["deny"], (role, rule))
            ignored = [r for r in p["permissions"]["deny"] if re.match(r"(Write|MultiEdit|NotebookEdit)\(", r)]
            self.assertEqual(ignored, [], "claude matches only Edit(path) rules for file edits")

    def test_the_hooks_come_from_managed_settings_that_a_session_cannot_override(self):
        m = json.loads(read(self.out + "/managed-settings.json"))
        self.assertIs(m["allowManagedHooksOnly"], True)
        self.assertEqual(sorted(m["hooks"]), ["PermissionRequest", "PreToolUse", "SessionEnd", "Stop"])
        for event, entries in m["hooks"].items():
            self.assertIn("/srv/acme/opt/hooks/guard.py " + event, entries[0]["hooks"][0]["command"])
        self.assertEqual(m["env"]["SESSION_ROOT"], "/srv/acme")
        self.assertEqual(m["env"]["SESSION_AUDIT_DIR"], "/srv/acme/shared/audit")
        self.assertNotIn("SESSION_ROLE", m["env"])
        self.assertEqual(m["env"]["SESSION_CLIENT_PATTERN"], r"\b(?:quillon|marisol)\b")
        self.assertEqual(m["env"]["FOUNDRY_HARNESS_TEST_PYTHON"], "/srv/acme/opt/test-venv/bin/python")

    def test_managed_settings_deny_and_forbid_bypass_what_a_session_profile_cannot_lift(self):
        # Managed settings outrank every file a session can write: a deny here holds even if ~/.claude/settings.json or a
        # repo's .claude/ allows the tool, and bypass mode (the skip-permissions flag) is switched off.
        perms = json.loads(read(self.out + "/managed-settings.json"))["permissions"]
        self.assertEqual(perms["disableBypassPermissionsMode"], "disable")
        for rule in ("Bash(sudo:*)", "Bash(su:*)", "Read(//etc/acme/**)", "Edit(//srv/acme/opt/**)", "Edit(//srv/acme/shared/claude/**)",
                     "Edit(//srv/acme/home/*/.claude/projects/**)", "Edit(//srv/acme/home/*/.claude/settings*.json)",
                     "Bash(basecamp:*)", "Bash(git commit --no-gpg" + "-sign:*)"):
            self.assertIn(rule, perms["deny"], rule)

    def test_the_audit_role_can_read_and_propose_but_not_write_run_or_edit(self):
        p = self.profile("audit")["permissions"]
        for tool in ("Edit", "Write", "MultiEdit", "NotebookEdit", "Bash"):
            self.assertNotIn(tool, p["allow"])
        self.assertIn("mcp__cac", p["allow"])
        for rule in ("Edit(//srv/acme/home/*/.claude/projects/**)", "Edit(//srv/acme/opt/**)", "Edit(//srv/acme/shared/claude/**)"):
            self.assertIn(rule, p["deny"])

    def test_the_weekly_audit_runs_with_the_audit_role(self):
        self.assertIn(' audit -p ', read(os.path.join(ROLE, "files/audit-run")))
        self.assertNotIn(" orchestrator ", read(os.path.join(ROLE, "files/audit-run")).replace("orchestrator profile", ""))

    def test_the_publish_service_has_its_own_user_and_runs_the_script_from_a_root_owned_dir(self):
        s = read(self.out + "/units/publish.service")
        for line in ("User=acme-publish", "EnvironmentFile=-/etc/acme/publish.env", "NoNewPrivileges=true", "ProtectSystem=strict",
                     "SESSION_PUBLISH_SCRIPT=/opt/acme-publish/publish.sh", "ExecStart=/usr/bin/python3 -I /opt/acme-publish/publish_queue.py"):
            self.assertIn(line, s)
        self.assertIn("PathExistsGlob=/srv/acme/shared/publish-queue/pending/*/READY", read(self.out + "/units/publish.path"))

    def test_pglast_is_pinned_to_the_version_the_tests_run_with(self):
        pinned = re.search(r"^pglast==(\S+)$", read(os.path.join(ROLE, "tests/requirements.txt")), re.M).group(1)
        self.assertRegex(read(os.path.join(ROLE, "defaults/main.yml")), r'foundry_harness_pglast_version: "%s"' % re.escape(pinned))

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
        self.assertEqual(names, {"round.service", "audit.service", "cac-listen.service", "router.service", "outbox.service", "apply.service", "publish.service", "ensayo@.service",
                                 "unit-failed@.service"})
        for path in services:
            if os.path.basename(path) in ("apply.service", "publish.service", "ensayo@.service", "unit-failed@.service"):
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

    def test_a_unit_in_a_restart_loop_is_stopped_and_told_in_cac(self):
        for name in ("router.service", "cac-listen.service"):
            unit = read(self.out + "/units/" + name).split("[Service]")[0]
            for line in ("StartLimitIntervalSec=900\n", "StartLimitBurst=5\n", "OnFailure=acme-unit-failed@%n.service\n"):
                self.assertIn(line, unit, name)
        # A oneshot on a timer never restarts, so a start limit on it would never trip.
        round_unit = read(self.out + "/units/round.service").split("[Service]")[0]
        self.assertIn("OnFailure=acme-unit-failed@%n.service\n", round_unit)
        self.assertNotIn("StartLimit", round_unit)
        handler = read(self.out + "/units/unit-failed@.service")
        for line in ("Type=oneshot\n", "EnvironmentFile=/srv/acme/opt/env/harness.env\n", "ExecStart=/usr/bin/python3 -I /srv/acme/opt/hooks/unit_failed.py %i\n"):
            self.assertIn(line, handler)
        self.assertNotRegex(handler, r"(?m)^OnFailure=")
        units = read(os.path.join(ROLE, "tasks/units.yml"))
        self.assertRegex(units, r"unit-failed@\.service[^\n]*\n(?:[^\n]*\n){0,8}?\s*loop: \"\{\{ foundry_harness_unit_users")
        self.assertIn("unit_failed.py", read(os.path.join(ROLE, "tasks/profiles.yml")))

    def test_the_router_finds_cac_mcp_even_if_route_py_names_it_bare(self):
        self.assertIn("Environment=PATH=/srv/acme/opt/bin:/usr/local/bin:/usr/bin:/bin\n", read(self.out + "/units/router.service"))

    def test_the_apply_service_runs_as_its_own_user_and_reads_the_credentials_file(self):
        s = read(self.out + "/units/apply.service")
        for line in ("User=acme-apply", "EnvironmentFile=-/etc/acme/apply.env", "NoNewPrivileges=true", "ProtectSystem=strict", "ExecStart=/opt/acme-apply/venv/bin/python -I /opt/acme-apply/apply_queue.py", "Environment=SESSION_ENSAYO_SOCKET=/run/acme-ensayo.sock\n", "Environment=SESSION_REPO_MIGRATIONS=/opt/acme-apply/repo-migrations\n"):
            self.assertIn(line, s)
        self.assertIn("PathExistsGlob=/srv/acme/shared/apply-queue/pending/*/READY", read(self.out + "/units/apply.path"))

    def test_the_ensayo_runs_in_its_own_unit_without_credentials_network_or_view_of_the_harness(self):
        sock = read(self.out + "/units/ensayo.socket")
        for line in ("ListenStream=/run/acme-ensayo.sock\n", "SocketUser=root\n", "SocketGroup=acme-apply\n", "SocketMode=0660\n", "Accept=yes\n"):
            self.assertIn(line, sock)
        svc = read(self.out + "/units/ensayo@.service")
        for line in ("DynamicUser=yes\n", "PrivateNetwork=yes\n", "ProtectHome=yes\n", "ProtectSystem=strict\n", "NoNewPrivileges=yes\n", "CapabilityBoundingSet=\n",
                     "RestrictAddressFamilies=AF_UNIX\n", "StandardInput=socket\n", "StandardOutput=socket\n",
                     "ExecStart=/opt/acme-ensayo/venv/bin/python -I /opt/acme-ensayo/ensayo.py --serve\n", "Environment=SESSION_PG_BIN=/usr/lib/postgresql/"):
            self.assertIn(line, svc)
        hidden = re.search(r"^InaccessiblePaths=(.*)$", svc, re.M).group(1).split()
        for path in ("-/srv/acme", "-/etc/acme", "-/opt/acme-apply", "-/opt/acme-publish", "-/run/acme-apply"):
            self.assertIn(path, hidden)
        self.assertNotRegex(svc, r"(?m)^(EnvironmentFile|User|Group|SupplementaryGroups|LoadCredential|SetCredential)=")
        self.assertNotRegex(svc, r"(?mi)^Environment=.*(token|op://|secret|password)")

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
                           "context.checked", "AskUserQuestion", "needs only the recent lookup", "What the guard is for", "read its reason, and do what it says", "Publishing to Basecamp", "A session holds no Basecamp login",
                           "A message to TCG never asks for decisions", "money they pay, deleting client data, an account or an access only they can open"):
                self.assertIn(phrase, text, (name, phrase))
        self.assertIn("/srv/acme/shared/apply-queue/pending", read(self.out + "/CLAUDE.md"))
        self.assertIn("/srv/acme/shared/inbox", read(self.out + "/round.md"))

    def test_the_round_reads_every_list_it_owns_and_leaves_handoffs(self):
        text = read(self.out + "/round.md")
        for phrase in ("## The board", "/srv/acme/shared/reparto.yml", "not only the space of the folder you run in", "spaceId",
                       "Demo list", "read the handoff of every task in progress", "move to done the ones whose work has shipped, saying how you checked",
                       "take the tasks listed as ready and hand each one to a session", "one builder session per task", "`update_task` with `handoff`"):
            self.assertIn(phrase, text, phrase)

    def test_the_two_service_account_check_of_verify_counts_a_service_account_token_or_the_reference_in_a_session_file(self):
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        code = textwrap.dedent(re.search(r"<<'PY'\n(.*?)\n\s*PY\n", verify, re.S).group(1))
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(d + "/home/acme-ann/.config/acme")
            code = (code.replace("{{ foundry_root }}", d).replace("{{ foundry_prefix }}", "acme")
                    .replace("{{ foundry_harness_local_env_rel }}", ".config/acme/local.env").replace("{{ foundry_harness_token_rel }}", ".config/acme/claude-token"))
            cases = (("CAC_TOKEN=x\n", "sk-ant-oat-invented", "0"), ("", "", "0"),
                     ("OP_SERVICE_ACCOUNT_TOKEN=anything\n", "sk-ant-oat-invented", "1"), ("export OP_SERVICE_ACCOUNT_TOKEN=\"x\"\n", "", "1"),
                     ("FULL_ACCESS_OP_REF=op://v/i/c\n", "", "1"), ("", "ops_invented", "1"), ("", "op://v/i/c", "1"))
            for env_body, token_body, expected in cases:
                with open(d + "/home/acme-ann/.config/acme/local.env", "w") as f:
                    f.write(env_body)
                with open(d + "/home/acme-ann/.config/acme/claude-token", "w") as f:
                    f.write(token_body)
                out = subprocess.run(["python3", "-I", "-c", code], capture_output=True, text=True)
                self.assertEqual(out.stdout.strip(), expected, (env_body, token_body))

    def test_verify_reports_a_usage_limit_and_flags_a_token_claude_refuses(self):
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        fn = textwrap.dedent(re.search(r"\n( *claude_state\(\) \{\n.*?\n *\}\n)", verify, re.S).group(1))
        cases = (("", "present"),
                 ("started\nYou've hit your weekly limit · resets Dec 8, 7pm (UTC)\n", "limit until Dec 8, 7pm (UTC)"),
                 ("Not logged in · Please run /login\nYou've hit your weekly limit · resets Dec 8, 7pm (UTC)\n", "limit until Dec 8, 7pm (UTC)"),
                 ("You've hit your weekly limit · resets Dec 8\nNot logged in · Please run /login\n", "rejected: Not logged in · Please run /login"),
                 ("Invalid API key · Fix external API key\n", "rejected: Invalid API key · Fix external API key"))
        for journal, expected in cases:
            out = subprocess.run(["bash", "-c", fn + "claude_state"], input=journal, capture_output=True, text=True)
            self.assertEqual(out.stdout.strip(), expected, journal)
        self.assertIn("select('search', ' claude=rejected') | list | length == 0", verify)

    def test_verify_reads_claude_only_since_the_token_changed(self):
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        fn = textwrap.dedent(re.search(r"\n( *token_since\(\) \{\n.*?\n *\}\n)", verify, re.S).group(1))
        with tempfile.TemporaryDirectory() as tmp:
            token = os.path.join(tmp, "token")
            open(token, "w").close()
            now = int(time.time())
            for age, expected in ((3600, now - 3600), (3 * 86400, now - 86400)):
                os.utime(token, (now - age, now - age))
                out = subprocess.run(["bash", "-c", fn + 'token_since "$1"', "_", token], capture_output=True, text=True)
                self.assertLessEqual(abs(int(out.stdout) - expected), 5, age)
        self.assertRegex(verify, r'journalctl _UID=[^\n]+? --since "@\$\(token_since \$h/\{\{ foundry_harness_token_rel \}\}\)"')

    @unittest.skipUnless(shutil.which("setfacl") or os.environ.get("CI") == "true", "setfacl is not installed")
    def test_what_only_a_queue_user_writes_loses_the_shared_default_acl(self):
        tasks = read(os.path.join(ROLE, "tasks/shared.yml"))
        fn = textwrap.dedent(re.search(r"\n( *close_dir\(\) \{.*?\n      \}\n)", tasks, re.S).group(1))
        with tempfile.TemporaryDirectory() as tmp:
            shared, runner, queue = tmp + "/shared", tmp + "/shared/prod-apply", tmp + "/shared/queue"
            os.makedirs(shared)
            subprocess.run(["setfacl", "-d", "-m", "g::rwx", shared], check=True)
            os.makedirs(runner + "/results")
            os.makedirs(queue + "/pending/job")
            open(runner + "/results/x.json", "w").close()
            for p in (runner, queue):
                os.chmod(p, 0o2750)
            out = subprocess.run(["bash", "-c", fn + 'close_dir yes "$1"; close_dir no "$2"; close_dir yes "$1"', "_", runner, queue], capture_output=True, text=True)
            self.assertEqual(out.stdout.strip().splitlines(), ["closed " + runner, "closed " + queue], out.stderr)
            for p in (runner, runner + "/results", runner + "/results/x.json", queue):
                self.assertEqual(os.stat(p).st_mode & 0o022, 0, p)
            self.assertNotIn("default:", subprocess.run(["getfacl", "-Rpc", runner], capture_output=True, text=True).stdout)
            self.assertTrue(os.stat(queue + "/pending/job").st_mode & 0o020, "pending stays open to the sessions")
            again = subprocess.run(["bash", "-c", fn + 'close_dir yes "$1"; close_dir no "$2"', "_", runner, queue], capture_output=True, text=True)
            self.assertEqual(again.stdout, "", "a second apply reports nothing: the default ACL pending keeps is not the queue's own")
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        self.assertIn("reject('search', '=0/0$') | list | length == 0", verify)

    def test_verify_counts_what_a_queue_directory_holds_that_its_own_user_does_not_own(self):
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        lines = [l for l in verify.splitlines() if 'echo "queue-open.$d=' in l]
        self.assertEqual(len(lines), 2)
        for line in lines:
            self.assertIn("! -user $(stat -c %U $p)", line)
            self.assertIn("-perm /022", line)

    def assertions(self, **extra):
        res = subprocess.run([ansible(), "-e", json.dumps(extra), os.path.join(ROLE, "tests/render/names.yml")], capture_output=True, text=True,
                             env=dict(os.environ, ANSIBLE_NOCOLOR="1", ANSIBLE_LOCALHOST_WARNING="False", ANSIBLE_INVENTORY_UNPARSED_WARNING="False"))
        return res.returncode, res.stdout + res.stderr

    def test_the_name_and_secret_assertions_accept_the_good_case_and_refuse_each_bad_one(self):
        self.assertEqual(self.assertions()[0], 0)
        bad = {
            "a token for someone who is not a foundry user": {"foundry_harness_claude_tokens": {"zed": {"vault": "v", "item": "i"}}},
            "tokens to read without an account": {"foundry_harness_op_account": ""},
            "an entry without an item": {"foundry_harness_claude_tokens": {"ann": {"vault": "v"}}},
            "an item that holds the full-access key": {"foundry_harness_claude_tokens": {"ann": {"vault": "v", "item": "acme_full_access"}}},
            "a service-account token handed to the publish user": {"foundry_harness_publish_env": {"OP_SERVICE_ACCOUNT_TOKEN": "x"}},
            "production on without the reference the token reads": {"foundry_harness_prod_enabled": True, "foundry_harness_apply_op_token": "ops_invented", "foundry_harness_full_access_ref": ""},
            "a listener who is not a user": {"foundry_harness_listener_user": "zed"},
            "a secret for someone who is not a foundry user": {"foundry_harness_user_secrets": {"zed": {"github": "op://v/i/f"}}},
            "a secret that is neither github nor cac": {"foundry_harness_user_secrets": {"ann": {"aws": "op://v/i/f"}}},
            "a secret that is not an op:// reference": {"foundry_harness_user_secrets": {"ann": {"github": "ghp_invented"}}},
            "a secret reference to the full-access item": {"foundry_harness_user_secrets": {"ann": {"cac": "op://v/acme_full_access/credential"}}},
            "a production switch that is not a boolean": {"foundry_harness_prod_enabled": "yes", "foundry_harness_full_access_ref": "op://v/item/credential"},
        }
        for name, extra in bad.items():
            rc, out = self.assertions(**extra)
            self.assertNotEqual(rc, 0, name)
            self.assertNotIn("ops_invented", out)

    def render_run(self, *args, **extra):
        out = tempfile.mkdtemp(dir=self.out)
        res = subprocess.run([ansible(), *args, "-e", "out=" + out, "-e", json.dumps(extra), os.path.join(ROLE, "tests/render/render.yml")], capture_output=True, text=True,
                             env=dict(os.environ, ANSIBLE_NOCOLOR="1", ANSIBLE_LOCALHOST_WARNING="False", ANSIBLE_INVENTORY_UNPARSED_WARNING="False"))
        return res, out

    def render_with(self, **extra):
        res, out = self.render_run(**extra)
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        return {name: read(os.path.join(out, name)) for name in ("apply.env", "publish.env", "queue-state")}

    def test_only_the_task_that_writes_the_apply_credentials_reads_the_token(self):
        # A token lookup that fails stands for a locked 1Password: everything else must run without it.
        locked = {"foundry_harness_prod_enabled": True, "foundry_harness_full_access_ref": "op://v/item/credential",
                  "foundry_harness_apply_op_token": "{{ lookup('ansible.builtin.pipe', 'exit 3') }}"}
        self.assertEqual(self.assertions(**locked)[0], 0, "the assertions resolve the token")
        res, _ = self.render_run("--skip-tags", "apply-credentials", **locked)
        self.assertEqual(res.returncode, 0, "something besides the credentials task reads the token")
        res, _ = self.render_run(**locked)
        self.assertNotEqual(res.returncode, 0, "the credentials task does not read the token")
        apply = read(os.path.join(ROLE, "tasks/apply.yml"))
        task = apply[apply.index("- name: Credentials of the apply user"):].split("\n- name:")[0]
        self.assertIn("tags: [apply-credentials]", task)
        self.assertNotIn("foundry_harness_apply_op_token", task.replace("{{ foundry_harness_apply_credentials }}", ""))
        users = [f for f in glob.glob(os.path.join(ROLE, "**/*"), recursive=True)
                 if os.path.isfile(f) and not f.endswith((".py", ".pyc")) and "foundry_harness_apply_op_token" in read(f)]
        self.assertEqual(sorted(os.path.relpath(f, ROLE) for f in users), ["defaults/main.yml", "vars/main.yml"])

    def test_production_is_off_by_default_and_then_no_queue_user_gets_a_credential(self):
        secrets = {"foundry_harness_apply_op_token": "ops_invented", "foundry_harness_full_access_ref": "op://v/item/credential",
                   "foundry_harness_publish_env": {"BASECAMP_TOKEN": "bc_invented"}}
        off = self.render_with(**secrets)
        self.assertEqual(off["queue-state"].strip(), "stopped False")
        for name in ("apply.env", "publish.env"):
            self.assertNotRegex(off[name], r"invented|op://|=", name)
        on = self.render_with(foundry_harness_prod_enabled=True, **secrets)
        self.assertEqual(on["queue-state"].strip(), "started True")
        self.assertIn("OP_SERVICE_ACCOUNT_TOKEN=ops_invented\nFULL_ACCESS_OP_REF=op://v/item/credential", on["apply.env"])
        self.assertIn("BASECAMP_TOKEN=bc_invented", on["publish.env"])

    def test_the_production_switch_is_read_by_verify_and_the_queues(self):
        verify = read(os.path.join(ROLE, "../../playbooks/foundry-harness-verify.yml"))
        self.assertIn("(foundry_harness_prod_enabled | bool) == ('path=active' in apply.stdout_lines)", verify)
        self.assertIn("(foundry_harness_prod_enabled | bool) == ('path=active' in publish.stdout_lines)", verify)
        self.assertIn("foundry_harness_prod_enabled | bool or 'credentials=0' in apply.stdout_lines", verify)
        self.assertIn("foundry_harness_prod_enabled | bool or 'login-lines=0' in publish.stdout_lines", verify)
        self.assertNotRegex(verify.split("tasks:")[0], r"foundry_harness/defaults")
        for name in ("apply.yml", "publish.yml"):
            tasks = read(os.path.join(ROLE, "tasks", name))
            self.assertIn('state: "{{ foundry_harness_queue_state }}"', tasks)
            self.assertIn('enabled: "{{ foundry_harness_prod_enabled | bool }}"', tasks)

    def test_github_goes_through_gh_and_the_tokens_only_through_local_env(self):
        g = read(self.out + "/gitconfig")
        self.assertRegex(g, r'\[credential "https://github.com"\]\s+helper =\s+helper = !/usr/bin/gh auth git-credential')
        tokens = read(os.path.join(ROLE, "tasks/tokens.yml"))
        self.assertIn("{'github': ['GH_TOKEN'], 'cac': ['CAC_TOKEN', 'CAC_NOTIFY_TOKEN']}", tokens)
        self.assertIn('path: "{{ foundry_root }}/home/{{ foundry_prefix }}-{{ item.user }}/{{ foundry_harness_local_env_rel }}"', tokens)
        self.assertIn('mode: "0600"', tokens)
        self.assertEqual(tokens.count("delegate_to: localhost"), 2)
        self.assertEqual(tokens.count("no_log: true"), 7)

    def test_a_token_pasted_with_a_line_break_reaches_the_user_whole(self):
        tokens = read(os.path.join(ROLE, "tasks/tokens.yml"))
        cleaners = re.findall(r"python3 -I -c '(import sys; sys\.stdout\.write[^']*)'", tokens)
        self.assertEqual(len(cleaners), 2)
        for code in cleaners:
            out = subprocess.run([sys.executable, "-I", "-c", code], input=" sk-ant-oat01-inv\r\nented_x\t \n", capture_output=True, text=True, check=True)
            self.assertEqual(out.stdout, "sk-ant-oat01-invented_x")
        shape = re.search(r"that: item.stdout is match\('([^']+)'\)", tokens).group(1)
        self.assertRegex("sk-ant-oat01-invented_x", shape)
        self.assertNotRegex("sk-ant-oat01-inv\nented", shape)

    def test_the_audit_prompt_only_proposes(self):
        text = read(os.path.join(ROLE, "files/audit.md"))
        for phrase in ("only proposals", "You do not edit memory, hooks, skills", "Auditoría semanal de comportamiento", "carries its evidence", "memory line", "hook rule", "skill edit"):
            self.assertIn(phrase, text)

    def test_the_env_file_carries_no_secret(self):
        env = read(self.out + "/harness.env")
        self.assertNotRegex(env, r"(?i)token=|password|secret|op://")


class TestsFindPglast(unittest.TestCase):
    def test_the_role_installs_pglast_in_a_venv_the_session_users_can_run(self):
        apply = read(os.path.join(ROLE, "tasks/apply.yml"))
        task = apply[apply.index("- name: pglast for the role's own tests"):]
        task = task.split("\n\n")[0]
        for text in ('"pglast=={{ foundry_harness_pglast_version }}"', 'virtualenv: "{{ foundry_harness_opt }}/test-venv"', "virtualenv_command: python3 -m venv"):
            self.assertIn(text, task)

    def test_the_test_runner_uses_the_python_the_host_names_when_pglast_is_missing(self):
        with tempfile.TemporaryDirectory(dir=os.path.join(ROLE, "../../../../../.tmp") if os.path.isdir(os.path.join(ROLE, "../../../../../.tmp")) else None) as d:
            stub = os.path.join(d, "python")
            with open(stub, "w") as f:
                f.write("#!/bin/sh\ncase \"$1\" in -c) exit 0;; esac\necho STUB-RAN \"$@\"\n")
            os.chmod(stub, 0o755)
            plain = os.path.join(d, "plain")
            with open(plain, "w") as f:
                f.write("#!/bin/sh\ncase \"$1\" in -c) exit 1;; esac\nexit 9\n")
            os.chmod(plain, 0o755)
            env = dict(os.environ, PYTHON=plain, FOUNDRY_HARNESS_TEST_PYTHON=stub, TMPDIR_FOR_TESTS=d)
            res = subprocess.run(["bash", os.path.join(ROLE, "tests/run.sh")], capture_output=True, text=True, env=env, timeout=60)
            self.assertIn("STUB-RAN", res.stdout + res.stderr)
            self.assertFalse(os.path.exists(os.path.join(d, "venv")), "no venv is made when the host names a python with pglast")


if __name__ == "__main__":
    unittest.main()
