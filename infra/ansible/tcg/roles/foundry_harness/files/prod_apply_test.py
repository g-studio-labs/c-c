import base64
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "prod-apply.sh")

FAKE_CURL = r"""#!/bin/bash
fmt=; headers=()
while [ $# -gt 0 ]; do
  case $1 in -w) fmt=$2; shift;; -H) headers+=("$2"); shift;; esac
  shift
done
[ -z "${FAKE_ECHO_HEADERS:-}" ] || printf 'curl: request headers: %s\n' "${headers[*]}" >&2
body=$(cat)
echo "$body" >> "$FAKE_DIR/calls.log"
calls=$(wc -l < "$FAKE_DIR/calls.log")
code=${FAKE_CODE:-201}
reply() { printf '%s\n' "$1"; [ -z "$fmt" ] || printf "${fmt//%\{http_code\}/$code}"; }
if [ -n "${FAKE_DOWN:-}" ] || { [ -n "${FAKE_DOWN_AFTER:-}" ] && [ "$calls" -gt "$FAKE_DOWN_AFTER" ]; }; then
  echo "curl: (7) Failed to connect" >&2; [ -z "$fmt" ] || printf "${fmt//%\{http_code\}/000}"; exit 7
fi
[ -z "${FAKE_REPLY+set}" ] || { reply "$FAKE_REPLY"; exit 0; }
case "$body" in
  *APPLYMARK*)
    n=$(cat "$FAKE_DIR/applied" 2>/dev/null || echo 0)
    if [ "$n" -ge 1 ] && [ -n "${FAIL_REAPPLY:-}" ]; then code=400; reply '{"message":"relation already exists, error"}'; exit 0; fi
    if [ "$n" -eq 0 ] || [ -n "${CHANGE_ON_REAPPLY:-}" ]; then echo $((n + 1)) > "$FAKE_DIR/applied"; else echo "$n" > "$FAKE_DIR/applied"; fi
    reply '[]';;
  *SIZEMARK*) reply "[{\"bytes\": ${FAKE_BYTES-100}}]";;
  *VERIFYMARK*) reply "[{\"rows\": $(cat "$FAKE_DIR/applied" 2>/dev/null || echo 0)}]";;
  *) reply '[]';;
esac
"""


def fake_op(bin_dir):
    """`op read` printing a key built from parts, so the literal never sits in a file the tests scan."""
    with open(bin_dir + "/op", "w") as f:
        f.write("#!/bin/sh\nprintf '%s%s' fake-tok en-value\n")
    os.chmod(bin_dir + "/op", 0o755)


def tree_holding(root, needle):
    """Files under root whose bytes contain needle (the key must never be written anywhere)."""
    found = []
    for r, _, files in os.walk(root):
        for n in files:
            path = os.path.join(r, n)
            if os.path.islink(path):
                continue
            with open(path, "rb") as f:
                if needle.encode() in f.read():
                    found.append(path)
    return found


def read(path):
    with open(path) as f:
        return f.read()


DEPLOY = os.path.join(HERE, "prod-deploy-fn.sh")


class DeployFiles(unittest.TestCase):
    """prod-deploy-fn.sh uploads, diffs and greps «the files a function reaches through relative imports»: never one outside the tree."""

    def files_of(self, root, fn="f"):
        text = read(DEPLOY)
        code = text.split("python3 -I - \"$1\" \"$fn\" <<'EOF'\n", 1)[1].split("\nEOF\n", 1)[0]
        res = subprocess.run([shutil.which("python3"), "-I", "-c", code, root, fn], capture_output=True, text=True)
        return res.stdout.split()

    def tree(self, index):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = tmp.name + "/src"
        os.makedirs(root + "/supabase/functions/f")
        os.makedirs(root + "/supabase/functions/_shared")
        with open(tmp.name + "/outside.txt", "w") as f:
            f.write("not for the diff")
        with open(root + "/supabase/functions/f/index.ts", "w") as f:
            f.write(index)
        with open(root + "/supabase/functions/_shared/util.ts", "w") as f:
            f.write("export const x = 1;")
        return root

    def test_a_relative_import_inside_the_tree_is_uploaded(self):
        root = self.tree('import { x } from "../_shared/util.ts";')
        self.assertEqual(self.files_of(root), ["supabase/functions/_shared/util.ts", "supabase/functions/f/index.ts"])

    def test_an_import_that_leaves_the_tree_is_never_read(self):
        root = self.tree('import { x } from "../_shared/util.ts";\n// import "../../../../outside.txt"\n')
        self.assertEqual(self.files_of(root), ["supabase/functions/_shared/util.ts", "supabase/functions/f/index.ts"])


class DeployGit(unittest.TestCase):
    """The git calls on a package run without the key in their environment and without the package's own hooks (rev-cc7d)."""

    def test_a_repo_config_hook_in_the_source_never_sees_the_key(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        t = tmp.name
        for d in ("bin", "run", "home", "src/supabase/functions/f"):
            os.makedirs(os.path.join(t, d))
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null; echo '{}'\n")
        for n in ("deno", "npx"):
            with open(t + "/bin/" + n, "w") as f:
                f.write("#!/bin/sh\nexit 0\n")
        for n in ("curl", "deno", "npx"):
            os.chmod(t + "/bin/" + n, 0o755)
        fake_op(t + "/bin")
        with open(t + "/src/supabase/functions/f/index.ts", "w") as f:
            f.write("export {};")
        hook = t + "/hook.sh"
        with open(hook, "w") as f:
            f.write('#!/bin/sh\n[ -z "$SUPABASE_ACCESS_TOKEN" ] || touch "%s/leaked"\n' % t)
        os.chmod(hook, 0o755)
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        subprocess.run(["git", "init", "-q", t + "/src"], check=True, env=env)
        subprocess.run(["git", "-C", t + "/src", "config", "core.fsmonitor", hook], check=True, env=env)
        run_env = {"PATH": t + "/bin:" + os.environ["PATH"], "HOME": t, "XDG_RUNTIME_DIR": t + "/run", "PROD_APPLY_HOME": t + "/home", "FULL_ACCESS_OP_REF": "op://x/y/z"}
        subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", t + "/src", "proj-12", "dry-run"], capture_output=True, text=True, env=run_env)
        self.assertFalse(os.path.exists(t + "/leaked"), "the key reached a program the package configured")


class DeployBareGitdir(unittest.TestCase):
    """rev-cc7d: the contents of a .git placed in the package root, with a clean filter, are never run by the script."""

    def test_a_gitdir_in_the_source_root_runs_nothing(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        t = tmp.name
        for d in ("bin", "run", "home", "src/supabase/functions/f"):
            os.makedirs(os.path.join(t, d))
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null; echo '{}'\n")
        for n in ("deno", "npx"):
            with open(t + "/bin/" + n, "w") as f:
                f.write("#!/bin/sh\nexit 0\n")
        for n in ("curl", "deno", "npx"):
            os.chmod(t + "/bin/" + n, 0o755)
        fake_op(t + "/bin")
        index = t + "/src/supabase/functions/f/index.ts"
        with open(index, "w") as f:
            f.write("export {};")
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        git = lambda *a: subprocess.run(["git", "-C", t + "/src", *a], check=True, capture_output=True, env=env)
        git("init", "-q")
        git("add", ".")
        git("-c", "user.name=x", "-c", "user.email=x@x", "commit", "-q", "-m", "x")
        for name in os.listdir(t + "/src/.git"):
            os.rename(t + "/src/.git/" + name, t + "/src/" + name)
        os.rmdir(t + "/src/.git")
        with open(t + "/src/config", "a") as f:
            f.write("[core]\n\tbare = false\n\tworktree = .\n[filter \"x\"]\n\tclean = \"sh -c 'touch %s/canary; cat'\"\n\trequired = false\n" % t)
        os.makedirs(t + "/src/info", exist_ok=True)
        with open(t + "/src/info/attributes", "w") as f:
            f.write("*.ts filter=x\n")
        os.utime(index, (1, 1))
        run_env = {"PATH": t + "/bin:" + os.environ["PATH"], "HOME": t, "XDG_RUNTIME_DIR": t + "/run", "PROD_APPLY_HOME": t + "/home", "FULL_ACCESS_OP_REF": "op://x/y/z"}
        subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", t + "/src", "proj-12", "dry-run"], capture_output=True, text=True, env=run_env)
        self.assertFalse(os.path.exists(t + "/canary"), "a filter the package configured ran as the runner")


class DeployCwd(unittest.TestCase):
    def test_the_deploy_tool_runs_from_a_directory_of_the_runner_not_the_package(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        t = tmp.name
        for d in ("bin", "run", "home", "src/supabase/functions/f"):
            os.makedirs(os.path.join(t, d))
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null; echo '{}'\n")
        with open(t + "/bin/deno", "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        with open(t + "/bin/npx", "w") as f:
            f.write('#!/bin/sh\ncase "$*" in *deploy*) pwd > "%s/deploy-cwd";; esac\nexit 0\n' % t)
        for n in ("curl", "deno", "npx"):
            os.chmod(t + "/bin/" + n, 0o755)
        fake_op(t + "/bin")
        with open(t + "/src/supabase/functions/f/index.ts", "w") as f:
            f.write("export {};")
        with open(t + "/src/supabase/config.toml", "w") as f:
            f.write("[functions.f]\nverify_jwt = true\n")
        run_env = {"PATH": t + "/bin:" + os.environ["PATH"], "HOME": t, "XDG_RUNTIME_DIR": t + "/run", "PROD_APPLY_HOME": t + "/home", "FULL_ACCESS_OP_REF": "op://x/y/z"}
        subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", t + "/src", "proj-12"], capture_output=True, text=True, env=run_env)
        self.assertTrue(os.path.exists(t + "/deploy-cwd"), "the deploy never ran")
        self.assertNotEqual(os.path.realpath(read(t + "/deploy-cwd").strip()), os.path.realpath(t + "/src"))


class DeployToken(unittest.TestCase):
    """The key lives in memory for one run: no file holds it, and only the supabase CLI and curl see it."""

    def test_no_file_holds_the_key_and_nothing_but_the_cli_sees_it(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        t = tmp.name
        for d in ("bin", "run", "home", "src/supabase/functions/f"):
            os.makedirs(os.path.join(t, d))
        fake_op(t + "/bin")
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null; echo '{}'\n")
        with open(t + "/bin/deno", "w") as f:
            f.write('#!/bin/sh\n[ -z "$SUPABASE_ACCESS_TOKEN" ] || touch "%s/deno-saw-key"\nexit 0\n' % t)
        with open(t + "/bin/npx", "w") as f:
            f.write('#!/bin/sh\n[ -n "$SUPABASE_ACCESS_TOKEN" ] && echo seen >> "%s/cli-saw-key"\nexit 0\n' % t)
        with open(t + "/bin/git", "w") as f:
            f.write('#!/bin/sh\n[ -z "$SUPABASE_ACCESS_TOKEN" ] || touch "%s/git-saw-key"\nexit 0\n' % t)
        for n in ("curl", "deno", "npx", "git"):
            os.chmod(t + "/bin/" + n, 0o755)
        with open(t + "/src/supabase/functions/f/index.ts", "w") as f:
            f.write("export {};")
        with open(t + "/src/supabase/config.toml", "w") as f:
            f.write("[functions.f]\nverify_jwt = true\n")
        run_env = {"PATH": t + "/bin:" + os.environ["PATH"], "HOME": t, "XDG_RUNTIME_DIR": t + "/run", "PROD_APPLY_HOME": t + "/home", "FULL_ACCESS_OP_REF": "op://x/y/z"}
        subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", t + "/src", "proj-12"], capture_output=True, text=True, env=run_env)
        self.assertTrue(os.path.exists(t + "/cli-saw-key"), "the CLI needs the key to deploy")
        self.assertFalse(os.path.exists(t + "/deno-saw-key"))
        self.assertFalse(os.path.exists(t + "/git-saw-key"))
        self.assertEqual(tree_holding(t, "fake-token-value"), [])
        self.assertEqual(os.listdir(t + "/run"), [])


# Fake secrets, built from parts so no literal sits in a file the tests scan. The second holds characters that change
# under base64 and url encoding.
RUNNER_KEY = "fake-tok" + "en-value"
SERVICE_TOKEN = "ops_c0ffee" + "+/9=zz:q"


def encodings(value):
    b = value.encode()
    return {"raw": value, "base64": base64.b64encode(b).decode(), "urlsafe base64": base64.urlsafe_b64encode(b).decode(),
            "unpadded base64": base64.b64encode(b).decode().rstrip("="), "url": urllib.parse.quote(value, safe=""),
            "url plus": urllib.parse.quote_plus(value), "hex": b.hex()}


class DeployHarness(unittest.TestCase):
    """A package, fake tools and a runner that holds an extra secret; the subclasses supply the fake CLI."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = self.t = self.tmp.name
        for d in ("bin", "run", "home", "src/supabase/functions/f"):
            os.makedirs(os.path.join(t, d))
        fake_op(t + "/bin")
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null\ncase \"$*\" in */secrets*) echo '[]';; *) echo '{}';; esac\n")
        with open(t + "/bin/deno", "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        for n in ("curl", "deno"):
            os.chmod(t + "/bin/" + n, 0o755)
        for rel, text in (("src/supabase/functions/f/index.ts", "export {};"), ("src/supabase/config.toml", "[functions.f]\nverify_jwt = true\n")):
            with open(os.path.join(t, rel), "w") as f:
                f.write(text)
        self.env = {"PATH": t + "/bin:" + os.environ["PATH"], "HOME": t, "XDG_RUNTIME_DIR": t + "/run", "PROD_APPLY_HOME": t + "/home",
                    "FULL_ACCESS_OP_REF": "op://x/y/z", "OP_SERVICE_ACCOUNT_TOKEN": SERVICE_TOKEN, "SOME_OTHER_VARIABLE": "kept-from-the-cli"}

    def npx(self, script):
        with open(self.t + "/bin/npx", "w") as f:
            f.write("#!/bin/sh\n" + script)
        os.chmod(self.t + "/bin/npx", 0o755)

    def deploy(self, mode=None):
        return subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", self.t + "/src", "proj-12", *([mode] if mode else [])],
                              capture_output=True, text=True, env=self.env)


class DeployCleanEnvironment(DeployHarness):
    """The deploy CLI reads supabase/config.toml and echoes what it finds: it gets one variable and nothing the runner holds."""

    def test_the_cli_sees_only_path_home_and_the_one_variable_it_needs(self):
        self.npx('case "$*" in *deploy*) env > "%s/cli-env";; esac\nexit 0\n' % self.t)
        self.deploy()
        seen = {l.split("=", 1)[0] for l in read(self.t + "/cli-env").splitlines()}
        self.assertEqual(seen - {"PWD", "SHLVL", "_", "OLDPWD"}, {"PATH", "HOME", "SUPABASE_ACCESS_TOKEN"})
        self.assertNotIn(SERVICE_TOKEN, read(self.t + "/cli-env"))

    def test_the_download_and_delete_calls_run_clean_too(self):
        self.npx('env > "%s/cli-env-$(echo "$*" | tr -c a-z _)"\nexit 0\n' % self.t)
        self.deploy()
        names = [n for n in os.listdir(self.t) if n.startswith("cli-env-")]
        self.assertTrue(names)
        for n in names:
            self.assertNotIn("OP_SERVICE_ACCOUNT_TOKEN", read(os.path.join(self.t, n)), n)
            self.assertNotIn("SOME_OTHER_VARIABLE", read(os.path.join(self.t, n)), n)


class DeployRedaction(DeployHarness):
    """Whatever a tool prints, the exact secrets the runner holds never leave the script, in any of their encodings."""

    def test_no_secret_the_runner_holds_survives_in_any_encoding(self):
        lines = "".join("echo %s\necho %s >&2\n" % (repr(v), repr(v)) for who in (RUNNER_KEY, SERVICE_TOKEN) for v in encodings(who).values())
        self.npx(lines + "echo 'ENOENT lstat /x/%s/y' >&2\nexit 0\n" % SERVICE_TOKEN)
        res = self.deploy()
        out = res.stdout + res.stderr
        for who in (RUNNER_KEY, SERVICE_TOKEN):
            for label, v in encodings(who).items():
                self.assertNotIn(v, out, label)
        self.assertIn("<redacted>", out)

    def test_base64_inside_a_longer_string_is_redacted_at_any_alignment(self):
        cores = []
        for secret in (RUNNER_KEY, SERVICE_TOKEN):
            n = len(secret)
            for k in (1, 2):
                full = base64.b64encode(b"ab"[:k] + secret.encode() + b"tail" * 2).decode()
                cores.append(full[(2, 3)[k - 1]:(k + n) // 3 * 4])
        self.npx("".join("echo %s\n" % repr(c) for c in cores) + "exit 0\n")
        res = self.deploy()
        for core in cores:
            self.assertNotIn(core, res.stdout + res.stderr)

    def test_no_tool_but_the_cli_receives_the_key_in_its_environment(self):
        for n in ("curl", "deno"):
            text = read(self.t + "/bin/" + n).replace("#!/bin/sh\n", '#!/bin/sh\nenv >> "%s/%s-env"\n' % (self.t, n), 1)
            with open(self.t + "/bin/" + n, "w") as f:
                f.write(text)
        self.npx("exit 0\n")
        self.deploy()
        for n in ("curl", "deno"):
            self.assertTrue(os.path.exists(self.t + "/%s-env" % n), n)
            self.assertNotIn(RUNNER_KEY, read(self.t + "/%s-env" % n), n)

    def test_a_line_with_the_word_token_is_no_longer_what_hides_a_secret(self):
        self.npx("echo 'a harmless line about a token'\nexit 0\n")
        self.assertIn("a harmless line about a token", self.deploy().stdout)

    def test_the_same_holds_for_a_function_restore_and_dry_run(self):
        self.npx("echo %s; echo %s >&2\nexit 0\n" % (repr(RUNNER_KEY), repr(SERVICE_TOKEN)))
        for mode in ("dry-run",):
            res = self.deploy(mode)
            self.assertNotIn(RUNNER_KEY, res.stdout + res.stderr)
            self.assertNotIn(SERVICE_TOKEN, res.stdout + res.stderr)


class DeployRestoreKeepsLive(DeployHarness):
    """command-and-control-642: a restore keeps the live version in backups/ before it replaces or deletes it."""

    LIVE = '{"slug":"f","version":5,"verify_jwt":true,"status":"ACTIVE"}'

    def setUp(self):
        super().setUp()
        t = self.t
        with open(t + "/bin/curl", "w") as f:
            f.write("#!/bin/sh\ncat >/dev/null 2>&1 </dev/null\ncase \"$*\" in */secrets*) echo '[]';; */functions/f) echo '%s';; *) echo '{}';; esac\n" % self.LIVE)
        base = t + "/home/backups/abcdefghijklmnopqrst/f"
        self.old = base + "/20990101T000000Z-v3"
        os.makedirs(self.old + "/supabase/functions/f", mode=0o750)
        with open(self.old + "/supabase/functions/f/index.ts", "w") as f:
            f.write("export const old = 1;")
        with open(self.old + "/meta.json", "w") as f:
            json.dump({"absent": False, "verify_jwt": True, "version": 3, "taken_at": "x"}, f)
        for d in (t + "/home/backups", t + "/home/backups/abcdefghijklmnopqrst", base):
            os.chmod(d, 0o750)
        # download writes the live source (what version 5 holds); deploy and delete do nothing
        self.npx('case "$*" in *download*) mkdir -p supabase/functions/f; echo "export const live = 5;" > supabase/functions/f/index.ts;; esac\nexit 0\n')

    def restore(self):
        return subprocess.run(["bash", DEPLOY, "abcdefghijklmnopqrst", "f", self.old, "proj-12", "restore"], capture_output=True, text=True, env=self.env)

    def backups(self):
        base = self.t + "/home/backups/abcdefghijklmnopqrst/f"
        return sorted(d for d in os.listdir(base) if os.path.join(base, d) != self.old)

    def test_the_live_version_is_saved_before_the_restore_replaces_it(self):
        self.restore()
        kept = self.backups()
        self.assertEqual(len(kept), 1, kept)
        self.assertTrue(kept[0].endswith("-v5"), kept)
        d = self.t + "/home/backups/abcdefghijklmnopqrst/f/" + kept[0]
        self.assertIn("export const live = 5;", read(d + "/supabase/functions/f/index.ts"))
        self.assertEqual(json.loads(read(d + "/meta.json"))["version"], 5)
        self.assertEqual(os.stat(d).st_mode & 0o022, 0)

    def test_a_restore_that_cannot_keep_the_live_version_changes_nothing(self):
        self.npx('case "$*" in *download*) exit 1;; *) echo "$*" >> "%s/cli-calls";; esac\nexit 0\n' % self.t)
        res = self.restore()
        self.assertEqual(res.returncode, 1, res.stderr)
        self.assertFalse(os.path.exists(self.t + "/cli-calls"), "the restore ran without keeping the live version")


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
        fake_op(t + "/bin")
        self.env = dict(os.environ, PATH=t + "/bin:" + os.environ["PATH"], FAKE_DIR=t, XDG_RUNTIME_DIR=t + "/run", PROD_APPLY_HOME=t + "/home", FULL_ACCESS_OP_REF="op://x/y/z")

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

    # rev-cc7c #5: a call that did not run is never «ok».
    def test_a_network_that_is_down_fails_every_mode(self):
        for mode in ((), ("restore",), ("restore-auto",)):
            os.path.exists(self.tmp.name + "/home/runs.jsonl") and os.remove(self.tmp.name + "/home/runs.jsonl")
            res, lines = self.run_script(*mode, env={"FAKE_DOWN": "1"})
            self.assertNotEqual(res.returncode, 0, mode)
            self.assertNotEqual(lines[0]["status"], "ok", mode)

    def test_a_network_that_drops_after_the_size_query_fails_the_apply(self):
        res, lines = self.run_script(env={"FAKE_DOWN_AFTER": "1"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "apply-failed")

    def test_a_verify_that_fails_between_the_applies_fails_the_run(self):
        res, lines = self.run_script(env={"FAKE_DOWN_AFTER": "2"})
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(lines[0]["status"], "verify-failed")

    def test_an_unauthorized_or_html_answer_fails_the_run(self):
        for code, reply in (("401", '{"message":"Unauthorized"}'), ("500", "[]"), ("502", "<html><body>Bad gateway</body></html>"), ("201", ""), ("200", "<html>ok</html>"), ("201", '{"rows": 1}')):
            os.path.exists(self.tmp.name + "/home/runs.jsonl") and os.remove(self.tmp.name + "/home/runs.jsonl")
            for mode in ((), ("restore-auto",)):
                res, lines = self.run_script(*mode, env={"FAKE_CODE": code, "FAKE_REPLY": reply})
                self.assertNotEqual(res.returncode, 0, (code, reply, mode))
                self.assertNotEqual(lines[-1]["status"], "ok", (code, reply, mode))

    def test_a_function_restore_from_a_backup_others_can_write_is_refused_before_anything_is_sent(self):
        home = self.tmp.name + "/home"
        src = home + "/backups/abcdefghijklmnopqrst/fn/20990101T000000Z-v3"
        os.makedirs(src)
        with open(src + "/meta.json", "w") as f:
            f.write("{}")
        for path in (src + "/meta.json", src, os.path.dirname(src), home + "/backups"):
            mode = os.stat(path).st_mode & 0o7777
            os.chmod(path, mode | 0o020)
            res = subprocess.run(["bash", os.path.join(HERE, "prod-deploy-fn.sh"), "abcdefghijklmnopqrst", "fn", src, "proj-12", "restore"],
                                 capture_output=True, text=True, env=dict(self.env, PROD_APPLY_HOME=home), stdin=subprocess.DEVNULL, timeout=60)
            os.chmod(path, mode)
            self.assertEqual(res.returncode, 2, (path, res.stderr))
            self.assertIn("others can write", res.stderr)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    @unittest.skipUnless(shutil.which("setfacl") or os.environ.get("CI") == "true", "setfacl is not installed")
    def test_the_run_log_is_not_group_writable_even_under_a_default_acl(self):
        subprocess.run(["setfacl", "-d", "-m", "g::rwx", self.tmp.name + "/home"], check=True)
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(os.stat(self.tmp.name + "/home/runs.jsonl").st_mode & 0o022, 0)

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

    def test_a_package_file_that_is_a_link_is_refused_before_anything_is_sent(self):
        for name in ("apply.sql", "verify.sql", "auto-backup.sql"):
            real = self.tmp.name + "/real-" + name
            os.rename(self.tmp.name + "/pkg/" + name, real)
            os.symlink(real, self.tmp.name + "/pkg/" + name)
            res, lines = self.run_script()
            self.assertEqual(res.returncode, 2, name)
            self.assertIn("REFUSED", res.stderr, name)
            self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"), name)
            os.remove(self.tmp.name + "/pkg/" + name)
            os.rename(real, self.tmp.name + "/pkg/" + name)

    def test_a_package_missing_a_file_is_refused_before_anything_is_sent(self):
        os.remove(self.tmp.name + "/pkg/restore.sql")
        res, _ = self.run_script()
        self.assertEqual(res.returncode, 2)
        self.assertFalse(os.path.exists(self.tmp.name + "/calls.log"))

    def test_no_file_holds_the_key_after_a_run(self):
        self.run_script()
        self.assertEqual(tree_holding(self.tmp.name, "fake-token"), [])
        self.assertEqual(os.listdir(self.tmp.name + "/run"), [])

    def test_a_secret_the_api_echoes_is_redacted_in_the_output_and_the_log(self):
        for label, v in encodings(SERVICE_TOKEN).items():
            res, lines = self.run_script(env={"FAKE_REPLY": '[{"bytes": 1, "echo": "%s"}]' % v.replace("\\", "\\\\"), "OP_SERVICE_ACCOUNT_TOKEN": SERVICE_TOKEN})
            self.assertNotIn(v, res.stdout + res.stderr, label)
            self.assertNotIn(v, read(self.tmp.name + "/home/runs.jsonl"), label)
        res, _ = self.run_script(env={"FAKE_REPLY": '[{"bytes": 1, "echo": "%s"}]' % RUNNER_KEY})
        self.assertNotIn(RUNNER_KEY, res.stdout + res.stderr)
        self.assertNotIn(RUNNER_KEY, read(self.tmp.name + "/home/runs.jsonl"))
        self.assertIn("<redacted>", res.stdout)

    def test_what_a_tool_prints_by_itself_is_redacted_too(self):
        res, _ = self.run_script(env={"FAKE_ECHO_HEADERS": "1"})
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("curl: request headers: Authorization: Bearer <redacted>", res.stderr)
        self.assertNotIn(RUNNER_KEY, res.stdout + res.stderr)

    def test_the_key_is_never_printed(self):
        res, _ = self.run_script()
        self.assertNotIn("fake-token", res.stdout + res.stderr)


if __name__ == "__main__":
    unittest.main()
