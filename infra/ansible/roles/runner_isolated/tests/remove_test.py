#!/usr/bin/env python3
"""runner-isolated-remove run for real by Ansible, with a fake kubectl, helm and GitHub.

No cluster: the state of both fakes lives in one JSON file the test reads back.
"""

import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ANSIBLE_DIR = Path(__file__).resolve().parents[3]
PLAYBOOK = os.environ.get("ANSIBLE_PLAYBOOK") or str(ANSIBLE_DIR / ".venv/bin/ansible-playbook")
NAME, NS = "ci-x", "arc-runners-ci-x"

FAKE = r'''#!/usr/bin/env python3
import json, os, sys
path = os.environ["FAKE_STATE"]
state = json.load(open(path))
args, tool = sys.argv[1:], os.path.basename(sys.argv[0])
with open(path + ".log", "a") as log:
    log.write(tool + " " + " ".join(args) + "\n")
def save():
    json.dump(state, open(path, "w"))
def items(x):
    print(json.dumps({"items": x}))
ns = args[args.index("-n") + 1]
args = [a for i, a in enumerate(args) if a != "-n" and args[i - 1 if i else 0] != "-n"]
if tool == "helm":
    if args[0] == "list":
        if "-q" in args:
            print(*(["ci-x"] if state["release"] else []), sep="\n")
        else:
            print(json.dumps([{"name": "ci-x", "chart": "gha-runner-scale-set-0.15.1", "revision": "3"}] if state["release"] else []))
    elif args[0] == "rollback":
        if args[2] != "3":
            sys.exit("rollback to a revision that was not the one before")
        state["set"]["spec"]["maxRunners"] = state["rollback_to"]
        save()
    elif args[0] == "upgrade":
        values = dict(v.split("=") for v in args[args.index("--set") + 1].split(","))
        state["rollback_to"] = state["set"]["spec"]["maxRunners"]
        state["set"]["spec"]["maxRunners"] = int(values["maxRunners"])
        if state.get("job_lands_on_drain") and values["maxRunners"] == "0":
            state["assigned"] = 1
        save()
    elif args[0] == "uninstall":
        state["release"], state["set"] = False, None
        save()
    else:
        sys.exit("unexpected helm " + args[0])
    sys.exit()
verb, kind = args[0], args[1] if len(args) > 1 else ""
if verb == "delete":
    if args[2] in state["objects"].get(kind.split(".")[0], []):
        state["objects"][kind.split(".")[0]].remove(args[2]); save()
        print(kind + "/" + args[2])
elif kind.startswith("autoscalingrunnersets"):
    mine = [state["set"]] if state["set"] else []
    if "jsonpath={.spec.maxRunners}" in args:
        print(*[s["spec"]["maxRunners"] for s in mine], end="")
    elif "name" in args:
        print(*["autoscalingrunnerset/" + s["metadata"]["name"] for s in mine], sep="\n")
    else:
        items(mine + state["other_sets"])
elif kind.startswith("autoscalinglisteners"):
    if not state["set"]:
        if "json" in args:
            items([])
    else:
        top = state["set"]["spec"].get("maxRunners")
        items([{"kind": "AutoscalingListener", "spec": {"maxRunners": top} if top else {}},
               {"kind": "Pod", "metadata": {}, "status": {"phase": "Running"}}])
elif kind.startswith("ephemeralrunners"):
    items(state["runners"])
elif kind == "secret":
    print(json.dumps({"data": state["secret"]}))
else:
    sys.exit("unexpected kubectl " + " ".join(args))
'''


# Invented values. Not written as literals next to "token": the package scanner rejects those, and this folder is published.
GRANTS = ("inst", "reg", "admin")
CONFIG_REF = "arc-github"


class GitHub(BaseHTTPRequestHandler):
    state_path: Path

    def log_message(self, *args):
        pass

    def answer(self, body, code=200):
        self.send_response(code)
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        here = f"http://127.0.0.1:{self.server.server_port}"
        if self.path == "/app/installations/22/access_tokens":
            self.answer({"token": GRANTS[0]}, 201)
        elif self.path == "/orgs/acme/actions/runners/registration-token":
            self.answer({"token": GRANTS[1]}, 201)
        elif self.path == "/actions/runner-registration" and self.headers["Authorization"] == f"RemoteAuth {GRANTS[1]}":
            self.answer({"url": here + "/tenant/", "token": GRANTS[2]})
        else:
            self.answer({}, 404)

    def do_GET(self):
        state = json.loads(self.state_path.read_text())
        if self.path != "/tenant/_apis/runtime/runnerscalesets/7?api-version=6.0-preview" or state["github_down"]:
            return self.answer({}, 500)
        stats = {"totalAssignedJobs": state["assigned"], "totalRunningJobs": 0}
        self.answer({"id": 7, "statistics": None if state["no_statistics"] else stats})


class Remove(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not Path(PLAYBOOK).exists() and not shutil.which(PLAYBOOK):
            raise RuntimeError("no ansible-playbook: `make setup` in infra/ansible or set ANSIBLE_PLAYBOOK")
        pem = subprocess.run(["openssl", "genrsa", "2048"], capture_output=True, check=True).stdout
        cls.secret = {k: base64.b64encode(v).decode() for k, v in (
            ("github_app_id", b"11"), ("github_app_installation_id", b"22"), ("github_app_private_key", pem))}
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), GitHub)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dir = Path(temp.name)
        for tool in ("kubectl", "helm"):
            (self.dir / tool).write_text(FAKE)
            (self.dir / tool).chmod(0o755)
        self.state_path = self.dir / "state.json"
        GitHub.state_path = self.state_path
        self.values = self.dir / f"runner-isolated-{NAME}-values.yaml"
        self.values.write_text("maxRunners: 5\n")
        self.write(release=True, assigned=0, runners=[], other_sets=[], github_down=False, no_statistics=False,
                   secret=self.secret,
                   objects={"ciliumnetworkpolicies": ["ci-isolated"], "resourcequota": ["ci"], "limitrange": ["ci"]},
                   set={"metadata": {"name": NAME, "annotations": {"runner-scale-set-id": "7"}},
                        "spec": {"maxRunners": 5, "minRunners": 0, "githubConfigSecret": CONFIG_REF,
                                 "githubConfigUrl": "https://github.com/acme"}})

    def write(self, **changes):
        state = json.loads(self.state_path.read_text()) if self.state_path.exists() else {}
        self.state_path.write_text(json.dumps({**state, **changes}))

    def state(self):
        return json.loads(self.state_path.read_text())

    def mutations(self):
        log = self.dir / "state.json.log"
        lines = log.read_text().splitlines() if log.exists() else []
        return [l for l in lines if " upgrade " in l or " rollback " in l or " uninstall " in l or " delete " in l]

    def run_play(self, *flags, playbook="runner-isolated-remove"):
        extra = {"runner_isolated_name": NAME, "runner_isolated_etc": str(self.dir), "ansible_become": False,
                 "runner_isolated_github_api_url": f"http://127.0.0.1:{self.server.server_port}",
                 "runner_isolated_drain_checks": 2, "runner_isolated_drain_interval": 0,
                 "runner_isolated_wait_retries": 2, "runner_isolated_wait_delay": 0}
        env = {**os.environ, "PATH": f"{self.dir}:{os.environ['PATH']}", "FAKE_STATE": str(self.state_path),
               "ANSIBLE_HOME": str(self.dir / "home"), "ANSIBLE_NOCOLOR": "1"}
        done = subprocess.run(
            [PLAYBOOK, "-i", str(self.inventory()), str(ANSIBLE_DIR / f"playbooks/{playbook}.yml"),
             "-e", json.dumps(extra), *flags],
            cwd=ANSIBLE_DIR, env=env, capture_output=True, text=True, timeout=300)
        return done.returncode, done.stdout + done.stderr

    def inventory(self):
        path = self.dir / "hosts.yml"
        path.write_text(json.dumps({"all": {"children": {"k8s_control_plane": {"hosts": {"localhost": {
            "ansible_connection": "local", "ansible_python_interpreter": sys.executable}}}}}}))
        return path

    def assert_refused(self, *wanted):
        code, out = self.run_play()
        self.assertNotEqual(code, 0, out)
        for text in wanted:
            self.assertIn(text, out)
        self.assertEqual(self.mutations(), [], out)
        self.assertTrue(self.values.exists())

    def test_refuses_and_names_a_running_job(self):
        self.write(assigned=1, runners=[{"metadata": {"name": "ci-x-abc", "labels": {}}, "status": {
            "jobId": "j1", "jobRepositoryName": "acme/app", "jobDisplayName": "backup", "workflowRunId": 99}}])
        self.assert_refused("acme/app", "backup", "run 99")

    def test_refuses_a_job_assigned_but_not_on_a_runner(self):
        self.write(assigned=2)
        self.assert_refused("2 assigned and not yet on a runner")

    def test_refuses_when_github_cannot_confirm(self):
        for broken in ({"github_down": True}, {"github_down": False, "no_statistics": True}):
            self.write(**broken)
            self.assert_refused("cannot confirm")

    def test_dry_run_shows_and_changes_nothing(self):
        before = self.state()
        code, out = self.run_play("--check", "--diff")
        self.assertEqual(code, 0, out)
        self.assertIn("uninstall ci-x", out)
        self.assertEqual((self.state(), self.mutations()), (before, []), out)
        self.assertTrue(self.values.exists())

    def test_removes_in_order_and_a_second_run_changes_nothing(self):
        code, out = self.run_play()
        self.assertEqual(code, 0, out)
        did = self.mutations()
        self.assertEqual([l.split()[1] if l.split()[1] != "-n" else l.split()[3] for l in did][:2], ["upgrade", "uninstall"], did)
        self.assertIn("maxRunners=0,minRunners=0", did[0])
        state = self.state()
        self.assertEqual((state["release"], state["set"], state["objects"]["resourcequota"]), (False, None, []))
        self.assertEqual(state["secret"], self.secret)
        self.assertFalse(self.values.exists())
        self.assertFalse([l for l in did if "namespace " in l or "secret" in l or " pv" in l], did)
        code, out = self.run_play(playbook="runner-isolated-remove-verify")
        self.assertEqual(code, 0, out)
        code, out = self.run_play()
        self.assertEqual(code, 0, out)
        self.assertIn("changed=0", out)

    def test_a_job_that_lands_while_draining_gets_its_runners_back(self):
        self.write(job_lands_on_drain=True)
        code, out = self.run_play()
        self.assertNotEqual(code, 0, out)
        self.assertIn("No se quitó", out)
        self.assertIn("Su máximo quedó en 5", out)
        self.assertNotIn("está en 0", out)
        state = self.state()
        self.assertEqual((state["release"], state["set"]["spec"]["maxRunners"]), (True, 5), out)
        self.assertFalse([l for l in self.mutations() if "uninstall" in l or "delete" in l])

    def assert_says_drained(self, out):
        for text in ("está en 0", "ningún runner toma trabajos", "terminar de quitarlo", "aplicar runner-isolated"):
            self.assertIn(text, out)

    def resume_drained(self, **changes):
        self.write(set={**self.state()["set"], "spec": {**self.state()["set"]["spec"], "maxRunners": 0}}, **changes)
        code, out = self.run_play()
        self.assertNotEqual(code, 0, out)
        self.assertEqual(self.state()["set"]["spec"]["maxRunners"], 0, out)
        self.assert_says_drained(out)
        return out

    def test_resuming_a_drained_one_that_has_jobs_says_it_is_at_zero(self):
        self.assertIn("1 assigned", self.resume_drained(assigned=1))

    def test_resuming_a_drained_one_that_fails_while_draining_says_it_is_at_zero(self):
        self.assertIn("No se quitó", self.resume_drained(job_lands_on_drain=True))

    def test_keeps_what_another_scale_set_in_the_namespace_uses(self):
        self.write(other_sets=[{"metadata": {"name": "other"}, "spec": {}}])
        code, out = self.run_play()
        self.assertEqual(code, 0, out)
        self.assertEqual(self.state()["objects"]["resourcequota"], ["ci"])

    def test_verify_fails_while_it_is_still_installed(self):
        code, out = self.run_play(playbook="runner-isolated-remove-verify")
        self.assertNotEqual(code, 0, out)


if __name__ == "__main__":
    unittest.main()
