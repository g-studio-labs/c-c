"""CI cost rules of .github/workflows (command-and-control-623): which jobs each event starts, and what is cancelled."""
import glob
import os
import shutil
import subprocess
import tempfile
import unittest

try:
    import yaml
except ImportError:
    yaml = None

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), *[".."] * 6))
WORKFLOWS = os.path.join(ROOT, ".github", "workflows")
IN_CI = os.environ.get("CI") == "true"
CHEAP_ON_PR = {"foundry-harness": {"changes", "test", "harness"}}
# Workflows that test on a pull request and on main; the cost rules below apply to them.
PR_CHECKS = ["foundry-harness", "mcp", "ops", "desktop", "desktop-platforms"]


def load(name):
    with open(os.path.join(WORKFLOWS, name + ".yml")) as f:
        doc = yaml.safe_load(f)
    doc["triggers"] = doc.pop(True, doc.get("on"))
    return doc


def jobs_started(doc, event, changed=True):
    """Jobs that run for an event, reading each `if` and `needs` the way Actions does (skipped dependency, skipped job)."""
    ran = set()
    for name, job in doc["jobs"].items():
        needs = job.get("needs", [])
        needs = [needs] if isinstance(needs, str) else needs
        cond = job.get("if")
        if cond is not None and "always()" in str(cond):
            ran.add(name)
            continue
        if any(n not in ran for n in needs):
            continue
        if cond is not None:
            cond = str(cond).replace("github.event_name", repr(event)).replace("needs.changes.outputs.harness", repr(str(changed).lower()))
            if not eval(cond.replace("true", "True").replace("&&", " and ")):
                continue
        ran.add(name)
    return ran


@unittest.skipUnless(yaml and (os.path.isdir(WORKFLOWS) or IN_CI), "needs PyYAML and the repository checkout")
class Workflows(unittest.TestCase):
    def test_push_runs_only_on_main(self):
        for path in glob.glob(os.path.join(WORKFLOWS, "*.yml")):
            doc = load(os.path.basename(path)[:-4])
            push = (doc["triggers"] or {}).get("push") if isinstance(doc["triggers"], dict) else None
            if push is not None:
                self.assertEqual((push or {}).get("branches"), ["main"], os.path.basename(path))

    def test_pull_requests_get_their_checks_through_pull_request(self):
        for name in PR_CHECKS:
            self.assertIn("pull_request", load(name)["triggers"], name)

    def test_a_new_push_cancels_only_pull_request_runs(self):
        for name in PR_CHECKS:
            conc = load(name)["concurrency"]
            self.assertIn("pull_request.number", conc["group"], name)
            self.assertIn("github.run_id", conc["group"], name)
            self.assertEqual(conc["cancel-in-progress"], "${{ github.event_name == 'pull_request' }}", name)

    def test_the_concurrency_group_is_not_the_callers(self):
        for name in PR_CHECKS:
            self.assertTrue(load(name)["concurrency"]["group"].startswith(name + "-"), name)

    def test_a_pull_request_runs_the_quick_jobs_only(self):
        self.assertEqual(jobs_started(load("foundry-harness"), "pull_request"), CHEAP_ON_PR["foundry-harness"])

    def test_main_the_merge_queue_and_a_dispatch_run_the_mutations(self):
        doc = load("foundry-harness")
        everything = set(doc["jobs"])
        for event in ("push", "merge_group", "workflow_dispatch"):
            self.assertEqual(jobs_started(doc, event), everything, event)

    def test_mutations_wait_for_the_tests(self):
        self.assertEqual(load("foundry-harness")["jobs"]["mutations"]["needs"], "test")

    def test_one_gate_speaks_for_every_job(self):
        gate = load("foundry-harness")["jobs"]["harness"]
        self.assertEqual(sorted(gate["needs"]), ["changes", "mutations", "test"])
        self.assertEqual(gate["if"], "always()")
        run = gate["steps"][1]["run"]
        self.assertIn('"$script" gate', run)
        env = gate["steps"][1]["env"]
        for flag, var, source in (("event", "EVENT", "github.event_name"), ("harness", "HARNESS", "needs.changes.outputs.harness"),
                                  ("changes", "CHANGES", "needs.changes.result"), ("test", "TEST", "needs.test.result"),
                                  ("mutations", "MUTATIONS", "needs.mutations.result")):
            self.assertIn('--%s "$%s"' % (flag, var), run)
            self.assertEqual(env[var], "${{ %s }}" % source)

    def test_both_decisions_know_the_base_they_read_the_script_from(self):
        jobs = load("foundry-harness")["jobs"]
        envs = [[s for s in jobs["changes"]["steps"] if s.get("id") == "diff"][0]["env"], jobs["harness"]["steps"][1]["env"]]
        for env in envs:
            self.assertEqual(env["PR_BASE"], "${{ github.event.pull_request.base.sha }}")
            self.assertEqual(env["GROUP_BASE"], "${{ github.event.merge_group.base_sha }}")
            self.assertEqual(env["PUSH_BASE"], "${{ github.event.before }}")
        self.assertEqual(jobs["harness"]["steps"][0]["with"]["fetch-depth"], 0)

    def test_a_decision_that_fails_runs_the_tests(self):
        jobs = load("foundry-harness")["jobs"]
        run = [step for step in jobs["changes"]["steps"] if step.get("id") == "diff"][0]["run"]
        self.assertIn('"$script" changes', run)
        self.assertIn("|| out=harness=true", run)
        self.assertEqual(jobs["test"]["if"], "needs.changes.outputs.harness != 'false'")

    def test_a_change_outside_the_harness_runs_nothing_heavy(self):
        doc = load("foundry-harness")
        for event in ("pull_request", "merge_group", "push"):
            self.assertEqual(jobs_started(doc, event, changed=False), {"changes", "harness"}, event)

    def test_the_merge_queue_event_is_listened_to(self):
        self.assertIn("merge_group", load("foundry-harness")["triggers"])


ROLE_DIR = "infra/ansible/tcg/roles/foundry_harness"
REAL_SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "ci_decide.py")


@unittest.skipUnless(yaml and (os.path.isdir(WORKFLOWS) or IN_CI), "needs PyYAML and the repository checkout")
class TrustedDecision(unittest.TestCase):
    """The decision runs the script the base ref has, so a pull request cannot rewrite the rule that judges it."""

    def setUp(self):
        from ci_decide_test import Repo
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = os.path.join(self.tmp.name, "repo")
        os.makedirs(self.root)
        self.repo = Repo(self.root)
        self.script = os.path.join(self.root, ROLE_DIR, "tests", "ci_decide.py")

    def install(self, text):
        self.repo.write(os.path.join(ROLE_DIR, "tests", "ci_decide.py"), text)

    def good(self):
        with open(REAL_SCRIPT) as f:
            return f.read()

    def step(self, job, index_or_id):
        steps = load("foundry-harness")["jobs"][job]["steps"]
        step = steps[index_or_id] if isinstance(index_or_id, int) else [s for s in steps if s.get("id") == index_or_id][0]
        return step["run"]

    def run_step(self, run, **env):
        out = os.path.join(self.tmp.name, "out")
        if os.path.exists(out):
            os.remove(out)
        full = dict(os.environ, ROLE=ROLE_DIR, RUNNER_TEMP=self.tmp.name, GITHUB_OUTPUT=out, **env)
        res = subprocess.run(["bash", "-e", "-c", run], cwd=self.root, env=full, capture_output=True, text=True)
        text = open(out).read() if os.path.exists(out) else ""
        return res.returncode, text.strip()

    def break_the_rule(self):
        self.install(self.good().replace("infra/ansible/tcg/", "infra/ansible/nothing/").replace(r"|\.github/workflows/", "|nothing/"))
        self.repo.commit("a pull request that breaks the paths")

    def test_the_decision_ignores_a_script_the_pull_request_broke(self):
        self.install(self.good())
        base = self.repo.commit("base with the script")
        self.break_the_rule()
        code, out = self.run_step(self.step("changes", "diff"), EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="")
        self.assertEqual((code, out), (0, "harness=true"))

    def test_the_decision_ignores_a_script_that_always_skips(self):
        self.install(self.good())
        base = self.repo.commit("base with the script")
        self.install("print('harness=false')\n")
        self.repo.commit("a pull request that always skips")
        code, out = self.run_step(self.step("changes", "diff"), EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="")
        self.assertEqual((code, out), (0, "harness=true"))

    def test_the_gate_ignores_a_script_that_always_passes(self):
        self.install(self.good())
        base = self.repo.commit("base with the script")
        self.install("import sys\nsys.exit(0)\n")
        self.repo.commit("a pull request that always passes")
        env = dict(EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="", HARNESS="true", CHANGES="success", TEST="failure", MUTATIONS="skipped")
        self.assertNotEqual(self.run_step(self.step("harness", 1), **env)[0], 0)

    def test_the_gate_still_passes_a_good_run_with_the_base_script(self):
        self.install(self.good())
        base = self.repo.commit("base with the script")
        self.repo.write("backend/x.go")
        self.repo.commit("change")
        env = dict(EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="", HARNESS="false", CHANGES="success", TEST="skipped", MUTATIONS="skipped")
        self.assertEqual(self.run_step(self.step("harness", 1), **env)[0], 0)

    def test_without_the_script_in_the_base_the_one_in_the_tree_is_used(self):
        base = self.repo.base
        self.install(self.good())
        self.repo.commit("the script arrives")
        code, out = self.run_step(self.step("changes", "diff"), EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="")
        self.assertEqual((code, out), (0, "harness=true"))
        self.repo.write("backend/x.go")
        base = self.repo.commit("more")
        self.repo.write("backend/y.go")
        self.repo.commit("more")
        self.assertEqual(self.run_step(self.step("changes", "diff"), EVENT="pull_request", PR_BASE=base, GROUP_BASE="", PUSH_BASE="")[1], "harness=false")


if __name__ == "__main__":
    unittest.main()
